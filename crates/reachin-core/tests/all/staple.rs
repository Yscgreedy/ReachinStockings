use reachin_core::{
    fabric::Fabric,
    staple::{Origin, Path, Profile, generate},
};
use serde::Deserialize;
use serde_json::{Value, json};

const COTTON: &str = include_str!("../../../../validation/staple-v1/cotton.json");
const WOOL: &str = include_str!("../../../../validation/staple-v1/wool.json");
const PLATED: &str = include_str!("../../../../validation/staple-v1/sheer-plated.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    fabric: Fabric,
    profile: Profile,
    seed: u64,
    material_id: u64,
}

fn stats(path: &Path) -> (f64, f64) {
    let mut length = 0.;
    let mut axial = 0.;
    for ab in path.points_mm.windows(2) {
        let dx = ab[1][0] - ab[0][0];
        assert!(dx >= 0. && (0.0..=100.).contains(&ab[1][0]));
        axial += dx;
        length += (dx * dx + (ab[1][1] - ab[0][1]).powi(2) + (ab[1][2] - ab[0][2]).powi(2)).sqrt();
    }
    (length, axial / length)
}

#[test]
fn frozen_geometry_and_mass() {
    for (input, ground, plating, rho) in [
        (COTTON, 2000., 0., 1540.),
        (WOOL, 3000., 0., 1310.),
        (PLATED, 2000., 220., 1540.),
    ] {
        let f: Fixture = serde_json::from_str(input).unwrap();
        let p = &f.profile;
        let c = generate(&f.fabric, p, f.seed, f.material_id).unwrap();
        assert_eq!(c.source, Origin::Derived);
        assert_eq!(c.ground_ug, ground);
        assert!((c.plating_ug - plating).abs() < 1e-9);
        assert_eq!(c.body.len(), 64);
        let mut mean = 0.;
        let mut cosine = 0.;
        let mut body = 0.;
        let mut hair = 0.;
        for path in c.body.iter().chain(&c.hairs) {
            assert!((p.diameter_um.min..=p.diameter_um.max).contains(&path.diameter_um));
            assert!(path.mass_ug > 0.);
        }
        for path in &c.body {
            let (len, cos) = stats(path);
            assert!((p.length_mm.min..=p.length_mm.max).contains(&len));
            mean += len / 64.;
            cosine += cos / 64.;
            body += path.mass_ug;
        }
        for path in &c.hairs {
            let (len, cos) = stats(path);
            assert!((p.hair_mm.min..=p.hair_mm.max).contains(&len));
            assert_eq!(cos, 0.);
            assert!(
                c.body
                    .iter()
                    .any(|b| b.points_mm.contains(&path.points_mm[0]))
            );
            hair += std::f64::consts::PI * (path.diameter_um / 2000.).powi(2) * len * rho;
        }
        assert!((hair - c.hairs.iter().map(|h| h.mass_ug).sum::<f64>()).abs() < 1e-9);
        assert!((body + hair - ground).abs() < 1e-9);
        let (length, axial, n, fly_ug) = if ground == 3000. {
            (60.383075269, 0.966680061, 91, 139.807776276)
        } else {
            (28.153230107, 0.978879150, 36, 14.511551316)
        };
        assert!((mean - length).abs() < 1e-8);
        assert!((cosine - axial).abs() < 1e-8);
        assert_eq!(c.hairs.len(), n);
        assert!((hair - fly_ug).abs() < 1e-8);
        println!(
            "{mean:.9} {cosine:.9} {} {body:.9} {hair:.9}",
            c.hairs.len()
        );
    }
}

#[test]
fn stable_material_address_and_zero_hair() {
    let mut f: Fixture = serde_json::from_str(PLATED).unwrap();
    // Two seam vertices and a coarse LOD vertex inherit the same canonical ID.
    let sample = |id, seed| generate(&f.fabric, &f.profile, seed, id).unwrap();
    let original = sample(f.material_id, f.seed);
    for (_, _, id) in [(0., 0, 231), (1., 0, 231), (0.5, 3, 231)] {
        assert_eq!(original, sample(id, f.seed));
    }
    assert_ne!(original.hairs, sample(232, f.seed).hairs);
    assert_ne!(original.hairs, sample(231, f.seed + 1).hairs);
    f.profile.hairs_per_mm.min = 0.;
    f.profile.hairs_per_mm.max = 0.;
    let bare = generate(&f.fabric, &f.profile, f.seed, f.material_id).unwrap();
    assert!(bare.hairs.is_empty());
    assert!((bare.body.iter().map(|b| b.mass_ug).sum::<f64>() - 2000.).abs() < 1e-9);
    for (a, b) in original.body.iter().zip(bare.body) {
        assert_eq!(a.points_mm, b.points_mm);
    }
}

#[test]
fn rejects_missing_unknown_and_unfunded() {
    let input: Value = serde_json::from_str(COTTON).unwrap();
    for key in [
        "diameter_um",
        "length_mm",
        "hair_mm",
        "hairs_per_mm",
        "twist_turns_m",
        "crimp_rad",
    ] {
        let mut v = input.clone();
        v["profile"].as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<Fixture>(v).is_err());
    }
    for (key, value) in [
        ("/profile/hair_mm/source", json!("unknown")),
        ("/profile/version", json!(2)),
        ("/fabric/0/yarn/strands/0/fibers/0/density", Value::Null),
        (
            "/fabric/0/yarn/strands/0/fibers/0/density/source",
            json!("unknown"),
        ),
        (
            "/fabric/0/yarn/strands/0/construction/spun/staple_length_mm",
            Value::Null,
        ),
        ("/fabric/0/yarn/strands/0/count/value", json!(0.01)),
    ] {
        let mut v = input.clone();
        *v.pointer_mut(key).unwrap() = value;
        if let Ok(f) = serde_json::from_value::<Fixture>(v) {
            assert!(generate(&f.fabric, &f.profile, 1, 2).is_err());
        }
    }
    let mut v = input;
    v["profile"]["extra_mass_ug"] = json!(1);
    assert!(serde_json::from_value::<Fixture>(v).is_err());
}

#[test]
fn legacy_serialization_is_unchanged() {
    let f: Fixture = serde_json::from_str(COTTON).unwrap();
    for construction in [
        r#"{"filament":{"filaments":24}}"#,
        r#"{"spun":{"staple_length_mm":null}}"#,
    ] {
        let frozen=r#"[{"role":"ground","yarn":{"covering":"Plain","strands":[{"source":"nominal","count":{"value":20.0,"system":"tex"},"construction":TYPE,"fibers":[{"material":"legacy","mass_fraction":1.0,"density":null}]}]}}]"#.replace("TYPE",construction);
        let fabric: Fabric = serde_json::from_str(&frozen).unwrap();
        assert!(generate(&fabric, &f.profile, 1, 2).is_err());
        assert_eq!(serde_json::to_vec(&fabric).unwrap(), frozen.as_bytes());
    }
}

#[test]
fn bounds_and_budget_fail_closed() {
    let mut f: Fixture = serde_json::from_str(WOOL).unwrap();
    let p = &mut f.profile;
    p.hairs_per_mm.min = 10.;
    p.hairs_per_mm.max = 10.;
    p.hair_mm.min = 10.;
    p.hair_mm.max = 10.;
    p.diameter_um.min = 100.;
    p.diameter_um.max = 100.;
    assert_eq!(
        generate(&f.fabric, p, 0, 0).unwrap_err(),
        "hairs exhaust ground mass"
    );
    for bad in [f64::NAN, f64::INFINITY, 11., -1.] {
        p.hairs_per_mm.max = bad;
        assert_eq!(
            generate(&f.fabric, p, 0, 0).unwrap_err(),
            "invalid or unsupported V1 staple distribution"
        );
    }
}
