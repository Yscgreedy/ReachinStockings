use super::*;
use reachin_core::{
    Recipe,
    layer_optics::{LayerOptics, Source},
};
use reachin_geometry::yarn::swatch;
use reachin_textile::optics::{
    bundle::{ComponentMode, Mode},
    layers,
};

#[test]
fn layer_ablation() {
    let recipe = Recipe {
        industrial: spec(),
        ..Default::default()
    };
    let b = Bundle::from_spec(&recipe.industrial).unwrap();
    let geometry = Reference::new(&b, None, 1., 0.).unwrap();
    let (v, l) = (ray(-30.), ray(30.));
    let record = geometry
        .query(
            DVec3::from_array(l.map(f64::from)),
            DVec3::from_array(v.map(f64::from)),
            1024,
        )
        .unwrap();
    let actual = crate::bundle::component_modes(&b, &record).unwrap();
    let clear: Vec<_> = actual
        .iter()
        .map(|a| ComponentMode {
            mode: Mode {
                angle: a.mode.angle,
                incident_r: a.nominal_mass as f32,
                view_r: a.nominal_mass as f32,
                view_t: a.nominal_mass as f32,
            },
            view_mass: a.nominal_mass,
            ..*a
        })
        .collect();
    let blocked: Vec<_> = clear
        .iter()
        .map(|a| ComponentMode {
            mode: Mode {
                angle: a.mode.angle,
                ..Mode::default()
            },
            ..*a
        })
        .collect();
    let unsupported: Vec<_> = blocked
        .iter()
        .map(|a| ComponentMode {
            view_mass: 0.,
            ..*a
        })
        .collect();
    let points = swatch(&b, None, 1.).unwrap();
    let f = coupon();
    for (name, tagged) in [
        ("clear", &clear),
        ("sample", &actual),
        ("blocked", &blocked),
        ("unsupported", &unsupported),
    ] {
        let eval = |r: &Recipe| layers::sample(r, f, 1., tagged, v, l).unwrap();
        let base = eval(&recipe);
        let coefficients: Vec<_> = tagged.iter().map(|a| a.mode).collect();
        let old = sample(f, &coefficients, v, l).unwrap();
        assert_eq!(base.hole, old.view.hole);
        assert!((base.covered.through[0] - old.view.yarn).abs() < 1e-6);
        assert!((base.covered.reflected[1] - old.view.reflected).abs() < 1e-6);
        assert!((base.covered.residual[2] - old.view.residual).abs() < 1e-6);
        assert!((base.covered.directional[2] - old.directional.unwrap()).abs() < 1e-6);
        let no_support = base.view_mass.iter().all(|&q| q == 0.);
        assert_eq!(
            base.unassigned_residual,
            [if no_support { f.coverage } else { 0. }; 3]
        );
        if name != "unsupported" {
            assert!(!no_support);
        }
        if name == "clear" {
            assert!(
                base.layers
                    .iter()
                    .all(|l| l.through[0] > 0. && l.directional[0] > 0.)
            );
        }
        if name == "sample" {
            assert!(base.covered.through[0] > 0. && base.covered.directional[0] > 0.);
        }
        if name == "unsupported" {
            assert!(no_support);
            assert_eq!(base.layers, [layers::Contribution::default(); 3]);
        }
        eprintln!(
            "{name} base T {:?} D {:?}",
            base.transmission(),
            base.covered.directional
        );
        for id in 0..3 {
            let mut edited = recipe.clone();
            edited.layer_optics.push(LayerOptics {
                component: id,
                material: recipe.industrial.components[id].material.clone(),
                source: Source::Example,
                ior: Some(1.62),
                roughness: Some(0.49),
                color_linear: Some([1., 0.5, 0.25]),
                absorption_per_mm: Some([2., 4., 8.]),
            });
            let after = eval(&edited);
            let unchanged = Bundle::from_spec(&edited.industrial).unwrap();
            assert_eq!(b.finished_denier(), unchanged.finished_denier());
            assert_eq!(b.table().0, unchanged.table().0);
            for (a, c) in points.iter().zip(swatch(&unchanged, None, 1.).unwrap()) {
                assert_eq!(a.points, c.points);
                assert_eq!(a.radius, c.radius);
            }
            assert_eq!(after.hole, base.hole);
            assert_eq!(after.nominal_mass, base.nominal_mass);
            assert_eq!(after.view_mass, base.view_mass);
            assert_eq!(after.unassigned_residual, base.unassigned_residual);
            for i in 0..3 {
                if id != i || name == "blocked" || name == "unsupported" {
                    assert_eq!(after.layers[i], base.layers[i]);
                } else {
                    let [r, g, b] = after.layers[i].through;
                    // The actual sampled geometry may remove support/escape
                    // entirely. Never fabricate a nonzero targeted response.
                    if base.layers[i].through[0] > 0. {
                        assert!(r > g && g > b);
                    } else {
                        assert_eq!([r, g, b], [0.; 3]);
                    }
                    if base.layers[i].directional[0] > 0. {
                        assert_ne!(after.layers[i].directional, base.layers[i].directional);
                    } else {
                        assert_eq!(after.layers[i].directional, [0.; 3]);
                    }
                }
                let c = after.covered;
                assert!(
                    (after.hole + c.through[i] + c.reflected[i] + c.residual[i] - 1.).abs() < 1e-6
                );
                for k in 0..3 {
                    let l = after.layers[i];
                    let budget = f64::from(l.through[k])
                        + f64::from(l.reflected[k])
                        + f64::from(l.residual[k]);
                    assert!((budget - f64::from(f.coverage) * after.view_mass[i]).abs() < 1e-6);
                }
            }
            eprintln!(
                "{name} {id} layer {:?} total T {:?} D {:?}",
                after.layers[id],
                after.transmission(),
                after.covered.directional
            );
        }
    }
}

#[test]
fn layer_linear_and_fallback() {
    let mut recipe = Recipe {
        industrial: IndustrialSpec::parse(include_str!("../../../../../docs/industrial-v1.json"))
            .unwrap(),
        ..Default::default()
    };
    let f = Filament {
        ior: 1.,
        beer_normal: 1.,
        coverage: 1.,
        ..coupon()
    };
    recipe.layer_optics.push(LayerOptics {
        component: 1,
        material: "PA66".into(),
        source: Source::Derived,
        ior: None,
        roughness: None,
        absorption_per_mm: None,
        color_linear: Some([0.5, 0.25, 0.]),
    });
    let probe = |id| {
        layers::sample(
            &recipe,
            f,
            1.,
            &[ComponentMode {
                component: id,
                mode: Mode::from_packed([0., 1., 1., 1.]),
                nominal_mass: 1.,
                view_mass: 1.,
            }],
            ray(0.),
            ray(0.),
        )
    };
    assert_eq!(probe(1).unwrap().transmission(), [0.5, 0.25, 0.]);
    assert_eq!(probe(0).unwrap().transmission(), [1.; 3]);
    assert!(probe(2).is_err());
    recipe.industrial = IndustrialSpec::for_weave_default(reachin_core::WeaveType::MicroRib);
    assert!(layers::chords(&recipe, 1.).is_none());
    recipe.industrial = IndustrialSpec::for_weave_default(reachin_core::WeaveType::OpaqueVelvet);
    assert!(layers::chords(&recipe, 1.).unwrap()[1] > 0.);
}
