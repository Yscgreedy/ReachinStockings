use reachin_core::{
    WeaveType,
    fabric::{Construction, Fabric, Role, Source, Yarn},
    industrial::IndustrialSpec,
    product::{Material, ProductDocument},
};
use serde_json::{Value, json};

const COTTON: &str = include_str!("../../../../validation/product-v1/cotton-plating.json");
const PLAIN: &str = include_str!("../../../../validation/product-v1/plain-cotton.json");
const TERRY: &str = include_str!("../../../../validation/product-v1/thick-terry.json");

fn sample() -> Value {
    serde_json::from_str(COTTON).unwrap()
}

#[test]
fn separate_plating_keeps_its_own_count_and_budget() {
    let mut doc = ProductDocument::from_json(PLAIN).unwrap();
    let old = doc.material.data.fabric_uses().unwrap();
    assert!(matches!(
        old[0].yarn.strands[0].construction,
        Construction::Spun {
            staple_length_mm: None
        }
    ));
    doc.material.data = serde_json::from_str(COTTON).unwrap();
    let caps = doc.validate().unwrap();
    assert!(caps.typed_fabric && !caps.legacy_recipe_roundtrip);
    let copy = ProductDocument::from_json(&doc.to_json_pretty().unwrap()).unwrap();
    assert_eq!(copy, doc);
    assert!(copy.into_recipe().unwrap_err().contains("unsupported"));
    let Material::Fabric(f) = doc.material.data else {
        panic!()
    };
    let [ground, plating] = f.uses() else {
        panic!()
    };
    assert_eq!((ground.role, plating.role), (Role::Ground, Role::Plating));
    let cotton = &ground.yarn.strands[0];
    assert!((cotton.count.tex() - 19.68470824827452).abs() < 1e-9);
    assert_eq!(cotton.fibers[0].mass_fraction, 1.0);
    let elastic = &plating.yarn.strands[0];
    assert_eq!(elastic.count.tex(), 2.2);
    assert_eq!(
        elastic.fibers[0].density.as_ref().unwrap().source,
        Source::Nominal
    );
    assert_eq!(
        f.unknown_properties(),
        ["fabric[0].yarn.strands[0].fibers[0].density.kg_m3"]
    );
}

fn blend(second: f64) -> Value {
    let mut data = sample()["fabric"].take();
    data.as_array_mut().unwrap().truncate(1);
    let strand = &mut data[0]["yarn"]["strands"][0];
    strand["construction"] = json!({"spun":{}});
    strand["count"] = json!({"value":40,"system":"NmMetric"});
    strand["fibers"] =
        json!([{"material":"wool","mass_fraction":0.7},{"material":"PA","mass_fraction":second}]);
    data
}

#[test]
fn wool_blend_closes_within_one_strand() {
    for delta in [-1e-9, 0., 1e-9] {
        let f: Fabric = serde_json::from_value(blend(0.3 + delta)).unwrap();
        assert_eq!(f.uses()[0].yarn.strands[0].fibers.len(), 2);
        assert_eq!(f.unknown_properties().len(), 3);
        assert!(!serde_json::to_string(&f).unwrap().contains("filaments"));
    }
    for delta in [-1.1e-9, 1.1e-9] {
        assert!(
            serde_json::from_value::<Fabric>(blend(0.3 + delta))
                .unwrap_err()
                .to_string()
                .contains("sum")
        );
    }
}

#[test]
fn textured_nylon_and_pile_are_explicit() {
    let mut material = sample();
    material["fabric"][1]["role"] = json!("pile");
    let strand = &mut material["fabric"][1]["yarn"]["strands"][0];
    strand["construction"] = json!({"textured":{"filaments":48}});
    strand["fibers"] = json!([{"material":"PA66","mass_fraction":1.0}]);
    let mut doc = ProductDocument::from_json(TERRY).unwrap();
    doc.material.data = serde_json::from_value(material).unwrap();
    assert_eq!(
        ProductDocument::from_json(&doc.to_json_pretty().unwrap()).unwrap(),
        doc
    );
    let mut plain = ProductDocument::from_json(PLAIN).unwrap();
    plain.material.data = doc.material.data;
    assert!(plain.validate().is_err());
}

#[test]
fn rejects_invalid_compositions_structures_and_provenance() {
    for (path, bad) in [
        ("/role", json!("plating")),
        ("/yarn/covering", json!("DCY")),
        ("/yarn/strands/0/fibers", json!([])),
        ("/yarn/strands/0/fibers/0/material", json!(" ")),
        ("/yarn/strands/0/fibers/0/mass_fraction", json!(-0.3)),
        (
            "/yarn/strands/0/fibers/0/density",
            json!({"kg_m3":0,"source":"nominal"}),
        ),
        ("/yarn/strands/0/fibers/0/density", json!({"kg_m3":1234})),
        (
            "/yarn/strands/0/construction",
            json!({"spun":{"filaments":10}}),
        ),
        (
            "/yarn/strands/0/construction",
            json!({"spun":{"staple_length_mm":-2}}),
        ),
        (
            "/yarn/strands/0/construction",
            json!({"filament":{"filaments":0}}),
        ),
        (
            "/yarn/strands/0/construction",
            json!({"textured":{"filaments":0}}),
        ),
        ("/yarn/strands/0/count/system", json!("Ne")),
        ("/yarn/strands/0/source", json!("invented")),
    ] {
        let mut doc: Value = serde_json::from_str(PLAIN).unwrap();
        let mut data = sample();
        *data["fabric"][0].pointer_mut(path).unwrap() = bad;
        doc["material"]["data"] = data;
        assert!(
            ProductDocument::from_json(&doc.to_string()).is_err(),
            "{path}"
        );
    }
    let f: Fabric = serde_json::from_value(blend(0.3)).unwrap();
    let mut feeds = f.uses().to_vec();
    feeds[0].yarn.strands[0].fibers[0].mass_fraction = f64::NAN;
    assert!(Fabric::try_from(feeds).is_err());
}

#[test]
fn unknown_polymer_does_not_inherit_nylon_density() {
    let mut spec = IndustrialSpec::for_weave_default(WeaveType::MicroRib);
    let nylon = Yarn::try_from(&spec).unwrap();
    assert_eq!(nylon.strands[0].fibers[0].material, "PA");
    assert_eq!(
        nylon.strands[0].construction,
        Construction::Filament { filaments: 40 }
    );
    spec.components[0].material = "unidentified".into();
    let yarn = Yarn::try_from(&spec).unwrap();
    assert_eq!(yarn.strands[0].fibers[0].material, "unidentified");
    assert_eq!(yarn.strands[0].fibers[0].density, None);
}
