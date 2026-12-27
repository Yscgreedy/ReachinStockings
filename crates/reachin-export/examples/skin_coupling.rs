//! Bake controlled #175 inputs for the #232 Cycles fixture.
use reachin_core::{OpenPbrSurface, Recipe, strain::Strain};
use reachin_textile::{baker::bake_with_field, optics::opacity_v1};
use serde_json::{Value, json};

fn main() {
    let manifest: Value =
        serde_json::from_str(include_str!("../../../validation/hosiery-v1/samples.json")).unwrap();
    let mut rows = Vec::new();
    for sample in ["black_20d", "opaque_100d"] {
        let mut input: Value =
            serde_json::from_str(include_str!("../../../validation/asset-v1/black.rsk.json"))
                .unwrap();
        let def = &manifest["samples"][sample];
        assert_eq!(def["recipe"], "black");
        if let Some(patch) = def["patch"].as_object() {
            for (section, fields) in patch {
                for (key, value) in fields.as_object().unwrap() {
                    input[section][key] = value.clone();
                }
            }
        }
        let recipe = Recipe::from_json(&input.to_string()).unwrap();
        let pbr = OpenPbrSurface::from_recipe(&recipe);
        for (hoop, axial) in [(1.0, 1.0), (1.5, 1.25)] {
            let strain = Strain {
                hoop,
                axial,
                shear: 0.0,
                area: hoop * axial,
            };
            let (maps, optics) =
                bake_with_field(&recipe, |_| 1.0, |_, row| row.fill(strain), true).unwrap();
            let optics = optics.unwrap();
            assert_eq!(optics.width, 512);
            // Same unadorned calf texel as optical_reference.
            let i = 405 * 512 + 223;
            let rgb: [u8; 3] = optics.pixels_rgb[3 * i..3 * i + 3].try_into().unwrap();
            let alpha = f32::from(maps.base_color.pixels[4 * i + 3]) / 255.0;
            let linear = rgb.map(|v| f32::from(v) / 255.0);
            let reference: Vec<_> = (0..=1000)
                .map(|j| {
                    1.0 - opacity_v1(
                        Some(linear),
                        alpha,
                        j as f32 / 1000.0,
                        pbr.stocking_ext.fresnel_beta,
                    )
                })
                .collect();
            assert!((reference[1000] + alpha - 1.0).abs() < 1.01 / 255.0);
            rows.push(
                json!({"sample":sample, "hoop":hoop, "axial":axial, "optics_rgb8":rgb,
                "openpbr":pbr, "reference":reference}),
            );
        }
    }
    println!("{}", serde_json::to_string(&rows).unwrap());
}
