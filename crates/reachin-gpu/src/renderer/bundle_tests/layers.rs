use super::*;
use reachin_core::{
    Recipe,
    layer_optics::{LayerOptics, Source},
};
use reachin_geometry::yarn::swatch;
use reachin_textile::optics::layers;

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
    let groups = modes(&b, &record).unwrap().1;
    let points = swatch(&b, None, 1.).unwrap();
    let f = coupon();
    for (name, escape) in [("clear", Some(1.)), ("sample", None), ("blocked", Some(0.))] {
        let mut m = groups;
        if let Some(p) = escape {
            for row in &mut m {
                row[2] = p;
                row[3] = p;
            }
        }
        let tagged: Vec<_> = m.iter().copied().enumerate().collect();
        let eval = |r: &Recipe| layers::sample(r, f, 1., &tagged, v, l).unwrap();
        let base = eval(&recipe);
        let old = sample(f, &m, v, l).unwrap();
        assert_eq!(base.hole, old.view.hole);
        assert!((base.covered.through[0] - old.view.yarn).abs() < 1e-6);
        assert!((base.covered.directional[2] - old.directional.unwrap()).abs() < 1e-6);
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
            for i in 0..3 {
                if id != i || name == "blocked" {
                    assert_eq!(after.layers[i], base.layers[i]);
                } else {
                    let [r, g, b] = after.layers[i].through;
                    assert!(
                        r > g && g > b && after.layers[i].directional != base.layers[i].directional
                    );
                }
                let c = after.covered;
                assert!(
                    (after.hole + c.through[i] + c.reflected[i] + c.residual[i] - 1.).abs() < 1e-6
                );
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
    let probe = |id| layers::sample(&recipe, f, 1., &[(id, [0., 1., 1., 1.])], ray(0.), ray(0.));
    assert_eq!(probe(1).unwrap().transmission(), [0.5, 0.25, 0.]);
    assert_eq!(probe(0).unwrap().transmission(), [1.; 3]);
    assert!(probe(2).is_err());
    recipe.industrial = IndustrialSpec::for_weave_default(reachin_core::WeaveType::MicroRib);
    assert!(layers::chords(&recipe, 1.).is_none());
    recipe.industrial = IndustrialSpec::for_weave_default(reachin_core::WeaveType::OpaqueVelvet);
    assert!(layers::chords(&recipe, 1.).unwrap()[1] > 0.);
}
