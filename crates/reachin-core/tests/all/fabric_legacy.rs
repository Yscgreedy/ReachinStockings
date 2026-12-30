use reachin_core::{
    Recipe,
    covered::{AcyProcess, DcyProcess, Hand},
    fabric::{Construction, Role},
    industrial::{Covering, IndustrialSpec, Unit, Yarn},
    product::ProductDocument,
    yarn_count::YarnCount,
};

fn check_migration(spec: IndustrialSpec, densities: &[f64]) {
    let recipe = Recipe {
        industrial: spec,
        ..Recipe::default()
    };
    let doc = ProductDocument::migrate_json("covered", &recipe.to_json_pretty().unwrap()).unwrap();
    let restored: ProductDocument =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(restored, doc);

    // Core and covers belong to one yarn, never separate plating feeds.
    let uses = restored.material.data.fabric_uses().unwrap();
    let [ground] = uses.as_slice() else {
        panic!("expected exactly one ground yarn")
    };
    assert_eq!(ground.role, Role::Ground);
    assert_eq!(ground.yarn.covering, recipe.industrial.covering);
    let components = &recipe.industrial.components;
    assert_eq!(ground.yarn.strands.len(), components.len());
    assert_eq!(
        ground
            .yarn
            .strands
            .iter()
            .map(|s| s.fibers[0].density.as_ref().unwrap().kg_m3)
            .collect::<Vec<_>>(),
        densities
    );
    for (strand, original) in ground.yarn.strands.iter().zip(components) {
        assert_eq!(strand.count, YarnCount::try_from(original).unwrap());
        assert_eq!(
            strand.construction,
            Construction::Filament {
                filaments: original.filaments
            }
        );
        assert_eq!(strand.fibers.len(), 1);
        assert_eq!(strand.fibers[0].material, original.material);
        assert_eq!(strand.fibers[0].mass_fraction, 1.0);
    }
    assert_eq!(
        Recipe::from_json(&restored.to_recipe_json().unwrap()).unwrap(),
        recipe
    );
}

fn fixture() -> IndustrialSpec {
    IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap()
}

#[test]
fn scy_keeps_winding_and_mixed_count_systems() {
    let mut spec = fixture();
    let process = spec.scy.as_mut().unwrap();
    process.hand = Hand::S;
    process.turns_per_m = 1475.0;
    process.draft = 2.75;
    check_migration(spec, &[1200., 1140.]);
}

#[test]
fn dcy_keeps_distinct_inner_and_outer_covers_in_order() {
    let mut spec = fixture();
    spec.covering = Covering::DCY;
    spec.scy = None;
    spec.components.push(Yarn {
        material: "PET".into(),
        linear_density: 33.0,
        unit: Unit::Dtex,
        filaments: 36,
    });
    spec.dcy = Some(DcyProcess {
        draft: 3.25,
        inner_turns_per_m: 1250.0,
        inner_hand: Hand::S,
        outer_turns_per_m: 960.0,
        outer_hand: Hand::Z,
        reference_mm: 6.0,
        core_kg_m3: 1210.0,
        inner_kg_m3: 1150.0,
        outer_kg_m3: 1380.0,
    });
    check_migration(spec, &[1210., 1150., 1380.]);
}

#[test]
fn acy_keeps_air_entanglement_parameters() {
    check_migration(
        IndustrialSpec {
            covering: Covering::ACY,
            scy: None,
            acy: Some(AcyProcess {
                draft: 2.5,
                nips_per_m: 135.0,
                entangle_factor: 0.625,
                reference_mm: 18.0,
                core_kg_m3: 1210.0,
                cover_kg_m3: 1150.0,
            }),
            ..fixture()
        },
        &[1210., 1150.],
    );
}
