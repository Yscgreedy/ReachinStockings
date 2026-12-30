use reachin_core::{
    BuiltinMannequin, Recipe,
    product::ProductDocument,
    sizing::{Dimensions, GlobalRest, SizeChart},
    strain::Reference,
};
use serde_json::{Value, json};

const CHART: &str = include_str!("../../../../validation/sizing-v1/chart.json");
const EXPECTED: &str = include_str!("../../../../validation/sizing-v1/ease.csv");

#[test]
fn all_nine_comparisons_match_frozen_signed_ease_without_resizing() {
    let chart: SizeChart = serde_json::from_str(CHART).unwrap();
    let before = serde_json::to_string(&chart).unwrap();
    let input = chart.input();
    assert_eq!(input.sizes.len(), 3);
    assert_eq!(input.body_table.data.bodies.len(), 3);
    let mut rows = EXPECTED.lines().skip(1);
    for (size, label) in input.sizes.iter().zip(["S", "M", "L"]) {
        assert_eq!(size.data.label, label);
        for (body, mannequin) in input
            .body_table
            .data
            .bodies
            .iter()
            .zip(BuiltinMannequin::ALL)
        {
            assert_eq!(body.key.id, mannequin.id());
            for result in chart.compare(label, &body.key).unwrap() {
                let row: Vec<_> = rows.next().unwrap().split(',').collect();
                assert_eq!(row.len(), 7);
                assert_eq!(&row[..2], &[label, mannequin.id()]);
                assert_eq!(json!(result.region), row[2]);
                let values = [
                    result.length.mm,
                    result.length.ratio,
                    result.circumference.mm,
                    result.circumference.ratio,
                ];
                for (value, expected) in values.into_iter().zip(&row[3..]) {
                    assert!(
                        (value - expected.parse::<f64>().unwrap()).abs() < 1e-12,
                        "{row:?}"
                    );
                }
            }
        }
    }
    assert!(rows.next().is_none());
    assert_eq!(serde_json::to_string(&chart).unwrap(), before);
    assert_eq!(serde_json::from_str::<SizeChart>(&before).unwrap(), chart);
}

#[test]
fn rejects_unknown_or_stale_choices_and_nonfinite_rust_inputs() {
    let chart: SizeChart = serde_json::from_str(CHART).unwrap();
    let mut input = chart.input().clone();
    let mut key = input.body_table.data.bodies[0].key.clone();
    assert!(chart.compare("XL", &key).is_err());
    key.revision += 1;
    assert!(chart.compare("M", &key).is_err());
    input.sizes[0].data.regions[0].dimensions.length_mm = f64::NAN;
    assert!(SizeChart::try_from(input).is_err());
}

#[test]
fn rejects_invalid_geometry_counts_identity_and_conflicts() {
    for (path, bad) in [
        ("/version", json!(2)),
        ("/body_table/key/revision", json!(0)),
        ("/body_table/data/source", json!("")),
        ("/body_table/data/bodies", json!([])),
        (
            "/body_table/data/bodies/1/key/id",
            json!("builtin_cc0_female_lower"),
        ),
        (
            "/body_table/data/bodies/0/data/0/circumference_mm",
            json!(0),
        ),
        ("/body_table/data/bodies/0/data/3/start_mm", json!(530)),
        ("/sizes/0/key/id", json!("demo-rest/M")),
        ("/sizes/0/data/label", json!("M")),
        ("/sizes/0/data/body_table/id", json!("other")),
        ("/sizes/0/data/body_table/revision", json!(2)),
        ("/sizes/0/data/heel_position_mm", json!(216)),
        ("/sizes/0/data/toe_allowance_mm", json!(-1)),
        ("/sizes/0/data/toe_allowance_mm", json!(205)),
        ("/sizes/0/data/regions", json!([])),
        ("/sizes/0/data/regions/0/needles", json!(0)),
        ("/sizes/0/data/regions/0/courses", json!(12.5)),
        ("/sizes/0/data/regions/1/dimensions/start_mm", json!(218)),
        ("/sizes/0/data/regions/1/dimensions/region", json!("calf")),
        ("/sizes/0/data/regions/3/dimensions/length_mm", json!(-1)),
    ] {
        let mut input: Value = serde_json::from_str(CHART).unwrap();
        *input.pointer_mut(path).unwrap() = bad;
        assert!(
            serde_json::from_value::<SizeChart>(input).is_err(),
            "{path}"
        );
    }
}

#[test]
fn global_adapter_preserves_legacy_recipe_and_reference() {
    let json = include_str!("../../../../validation/asset-v1/black.rsk.json");
    let old = Recipe::from_json(json).unwrap();
    let before = Reference::from_recipe(&old).unwrap();
    let doc = ProductDocument::migrate_json("black", json).unwrap();
    assert_eq!(
        doc.global_rest().unwrap(),
        GlobalRest {
            length_mm: 600.,
            circumference_mm: 240.
        }
    );
    let restored = doc.into_recipe().unwrap();
    assert_eq!(restored, old);
    let after = Reference::from_recipe(&restored).unwrap();
    assert_eq!(before.metres, after.metres);
    assert_eq!(before.frequency, after.frequency);
    let cotton = ProductDocument::from_json(include_str!(
        "../../../../validation/product-v1/plain-cotton.json"
    ))
    .unwrap();
    assert_eq!(
        cotton.global_rest().unwrap(),
        GlobalRest {
            length_mm: 190.,
            circumference_mm: 165.
        }
    );
}


fn set_tiny_seam(
    regions: &mut [Dimensions; 6],
    foot_length: f64,
    ankle_start: f64,
    ankle_length: f64,
) {
    regions[0].length_mm = foot_length;
    regions[1].start_mm = ankle_start;
    regions[1].length_mm = ankle_length;
    let mut end = ankle_start + ankle_length;
    for region in &mut regions[2..] {
        region.start_mm = end;
        end += region.length_mm;
    }
}

#[test]
fn seam_tolerance_does_not_allow_repeated_or_reversed_endpoints() {
    let chart: SizeChart = serde_json::from_str(CHART).unwrap();
    // Exactly representable lengths, small enough that even the malformed
    // seams satisfy the original 1e-9 mm continuity tolerance.
    let unit = 2.0_f64.powi(-34);
    let foot_length = 4.0 * unit;
    for (name, start, length, accepted) in [
        ("duplicate starts", 0.0, 5.0 * unit, false),
        ("duplicate ends", 2.0 * unit, 2.0 * unit, false),
        ("reversed ends", 2.0 * unit, unit, false),
        ("contiguous", foot_length, 2.0 * unit, true),
        ("rounding overlap", 3.0 * unit, 2.0 * unit, true),
        ("rounding gap", 5.0 * unit, 2.0 * unit, true),
    ] {
        assert!((start - foot_length).abs() <= 1e-9);
        for body in [true, false] {
            let mut input = chart.input().clone();
            if body {
                let regions = &mut input.body_table.data.bodies[0].data;
                set_tiny_seam(regions, foot_length, start, length);
            } else {
                let size = &mut input.sizes[0].data;
                let mut regions = size.regions.map(|region| region.dimensions);
                set_tiny_seam(&mut regions, foot_length, start, length);
                for (region, dimensions) in size.regions.iter_mut().zip(regions) {
                    region.dimensions = dimensions;
                }
                size.heel_position_mm = 2.0 * unit;
                size.toe_allowance_mm = unit;
            }

            // Preserve exact binary endpoints through serde's Value: this
            // test isolates the chart validator from decimal parse rounding.
            let json = serde_json::to_value(&input).unwrap();
            let direct = SizeChart::try_from(input);
            let deserialized = serde_json::from_value::<SizeChart>(json);
            assert_eq!(direct.is_ok(), accepted, "{name}, body={body}: {direct:?}");
            assert_eq!(
                deserialized.is_ok(),
                accepted,
                "{name}, body={body}: {deserialized:?}"
            );
            if !accepted {
                assert!(direct.unwrap_err().contains("strictly increasing"));
                assert!(
                    deserialized
                        .unwrap_err()
                        .to_string()
                        .contains("strictly increasing")
                );
            }
        }
    }
}
