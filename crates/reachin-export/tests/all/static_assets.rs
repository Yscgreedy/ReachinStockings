//! Exercise the public entry point with compile-time fixtures only.
use reachin_body::BodySource;
use reachin_core::{
    BodyInputOrientation, BodyInputUnits, ExportFitBasis, ExternalBodyInput, Recipe,
};
use reachin_export::{StaticBody, generate_static_assets};
use serde_json::{Value, json};

fn black() -> Recipe {
    Recipe::from_json(include_str!("../../../../validation/asset-v1/black.rsk.json")).unwrap()
}

fn close(actual: &[f32], expected: &Value, tolerance: f64) {
    let values = expected.as_array().unwrap();
    assert_eq!(actual.len(), values.len());
    for (&a, b) in actual.iter().zip(values) {
        assert!(
            (f64::from(a) - b.as_f64().unwrap()).abs() <= tolerance,
            "{a} vs {b}"
        );
    }
}

#[test]
fn independent_specular_roughness_changes_only_orm_green_and_material_scalar() {
    let mut recipe = black();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let baseline = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let mut previous = None;
    for roughness in [0.0, 0.2, 0.5, 0.8, 1.0] {
        recipe.textile.specular_roughness_override = Some(roughness);
        let asset = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
        let mut material = baseline.pbr.clone();
        material.specular_roughness = roughness;
        assert_eq!(asset.pbr, material);
        assert_eq!(asset.lods.len(), baseline.lods.len());
        assert_eq!(asset.tangent_warnings, baseline.tangent_warnings);
        assert_eq!(asset.topology_warnings, baseline.topology_warnings);
        for (actual, expected) in asset.lods.iter().zip(&baseline.lods) {
            let (actual, expected) = (actual.mesh(), expected.mesh());
            assert_eq!(actual.indices, expected.indices);
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&actual.vertices),
                bytemuck::cast_slice::<_, u8>(&expected.vertices)
            );
        }

        let (got, auto) = (&asset.textures, &baseline.textures);
        for (actual, expected) in [
            (&got.base_color, &auto.base_color),
            (&got.normal, &auto.normal),
            (&got.micro_detail_normal, &auto.micro_detail_normal),
            (&got.denier_stretch_alpha, &auto.denier_stretch_alpha),
            (&got.body_occlusion_mask, &auto.body_occlusion_mask),
        ] {
            assert_eq!((actual.width, actual.height), (expected.width, expected.height));
            assert!(actual.pixels == expected.pixels);
        }
        assert!(got.displacement_u16 == auto.displacement_u16);
        assert!(asset.optical_footprint.unwrap().pixels_rgb
            == baseline.optical_footprint.as_ref().unwrap().pixels_rgb);
        assert_eq!(got.orm.pixels.len(), auto.orm.pixels.len());
        let green: Vec<_> = got.orm.pixels.as_chunks::<4>().0.iter().zip(auto.orm.pixels.as_chunks::<4>().0)
            .map(|(actual, expected)| {
                assert_eq!([actual[0], actual[2], actual[3]], [expected[0], expected[2], expected[3]]);
                assert!((31..=235).contains(&actual[1]), "expected the existing sampled clamp");
                actual[1]
            })
            .collect();
        if roughness == 0.5 {
            assert!(green.iter().min() < green.iter().max(), "local roughness was flattened");
        }
        if let Some(prior) = previous {
            let prior: Vec<u8> = prior;
            assert!(green.iter().zip(&prior).all(|(a, b)| a >= b));
            assert!(green.iter().zip(&prior).any(|(a, b)| a > b));
        }
        previous = Some(green);
    }

    for invalid in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        recipe.textile.specular_roughness_override = Some(invalid);
        let Err(error) = generate_static_assets(&recipe, StaticBody::Bundled) else {
            panic!("invalid programmatic roughness accepted: {invalid}");
        };
        assert!(error.contains("specular_roughness_override"), "{error}");
    }
}

#[test]
fn bind_pose_matches_asset_v1_without_glb_or_png() {
    let recipe = black();
    let expected: Value =
        serde_json::from_str(include_str!("../../../../validation/asset-v1/expected.json")).unwrap();
    let result = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    assert_eq!(expected["version"], 1);
    assert_eq!(expected["mannequin"], json!(recipe.pose.mannequin));
    assert_eq!(result.lods.len(), 3);
    assert!(result.topology_warnings.is_empty());
    assert!(result.tangent_warnings.is_empty());
    assert!(result.reference.is_some());
    assert!(result.assets.contact.is_some());
    let lod = &result.lods[0];
    assert!(lod.has_tangents());
    let mesh = lod.mesh();
    assert_eq!(expected["vertex_count"], mesh.vertices.len());
    assert_eq!(expected["triangles"], mesh.tri_count());
    let mut pieces: Vec<_> = lod.topology.pieces.iter().map(|p| p.triangles).collect();
    pieces.sort_unstable();
    assert_eq!(expected["piece_triangles"], json!(pieces));
    let mut checksum = crc32fast::Hasher::new();
    for index in &mesh.indices {
        checksum.update(&index.to_le_bytes());
    }
    assert_eq!(
        expected["index_crc32"],
        format!("{:08x}", checksum.finalize())
    );

    let pbr = &result.pbr;
    let material = &expected["material"];
    close(&pbr.fuzz_color, &material["glb_sheen"], 1e-6);
    for (name, value) in [
        ("glb_coat", pbr.coat_weight),
        ("glb_anisotropy", pbr.specular_roughness_anisotropy),
        ("specular_ior", pbr.specular_ior),
        ("specular_roughness", pbr.specular_roughness),
        ("denier", pbr.stocking_ext.denier),
        ("stretch_power", pbr.stocking_ext.stretch_power),
        ("fresnel_beta", pbr.stocking_ext.fresnel_beta),
        ("absorption_k", pbr.stocking_ext.absorption_k),
    ] {
        assert!(
            (f64::from(value) - material[name].as_f64().unwrap()).abs() <= 1e-6,
            "{name}"
        );
    }

    let image = &result.textures.base_color;
    let optics = result.optical_footprint.unwrap();
    assert_eq!(expected["resolution"], image.width);
    assert_eq!((optics.width, optics.height), (image.width, image.height));
    for sample in expected["samples"].as_array().unwrap() {
        let corner = sample["corner"].as_u64().unwrap() as usize;
        let vertex = &mesh.vertices[mesh.indices[corner] as usize];
        close(&vertex.position, &sample["position_m"], 1e-5);
        close(&vertex.normal, &sample["normal"], 1e-4);
        close(&vertex.tangent, &sample["tangent"], 1e-4);
        let [u, v] = vertex.uv;
        let v = 1.0 - v;
        close(&[u, v], &sample["uv"], 1e-6);
        let x = (u.rem_euclid(1.) * image.width as f32) as u32;
        let y = ((v * image.height as f32) as u32).min(image.height - 1);
        assert_eq!(sample["pixel"], json!([x, y]));
        let pixel = (x + y * image.width) as usize;
        assert!(
            sample["alpha8"]
                .as_u64()
                .unwrap()
                .abs_diff(image.pixels[4 * pixel + 3] as u64)
                <= 1
        );
        for i in 0..3 {
            let actual = optics.pixels_rgb[pixel * 3 + i];
            assert!(
                sample["optics_rgb8"][i]
                    .as_u64()
                    .unwrap()
                    .abs_diff(actual as u64)
                    <= 1
            );
        }
    }
}

#[test]
fn explicit_mesh_uses_caller_buffers_and_alignment_even_with_unreadable_path() {
    let (points, _, indices, _, _) = BodySource::BUNDLED_DEFAULT
        .load()
        .unwrap()
        .preview_mesh_override()
        .unwrap();
    let positions: Vec<_> = points.iter().map(|p| (100.0 * *p).to_array()).collect();
    let mut recipe = black();
    recipe.body_mesh_required = true;
    recipe.body_mesh_path = Some("should-not-be-read.glb".into());
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::Cm,
    });
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.export.export_lods = false;
    recipe.export.optics_v1 = false;
    recipe.export.macro_resolution = 256;
    recipe.silhouette.s_end = 0.78;
    let generate = |r: &Recipe| {
        generate_static_assets(
            r,
            StaticBody::Mesh {
                positions: &positions,
                indices: &indices,
            },
        )
    };
    let result = generate(&recipe).unwrap();
    assert_eq!(result.lods.len(), 1);
    assert!(!result.lods[0].mesh().indices.is_empty());
    let alignment = result.alignment.unwrap();
    assert_eq!(alignment.normalization.explicit_input, recipe.body_input);
    assert_eq!(alignment.normalization.meters_per_position_unit, 0.01);
    assert!(result.optical_footprint.is_none());
    assert_eq!(result.topology_warnings.len(), 1);
    assert!(!result.lods[0].topology.matches_style());
    recipe.export.require_style_topology = true;
    assert!(
        generate(&recipe)
            .err()
            .unwrap()
            .contains("Style topology mismatch")
    );
    assert!(generate_static_assets(&recipe, StaticBody::Bundled).is_err());
}

#[test]
fn invalid_raw_input_fails_before_meshing() {
    let recipe = black();
    let reject = |positions: &[[f32; 3]], indices: &[u32], message: &str| {
        let error = generate_static_assets(&recipe, StaticBody::Mesh { positions, indices })
            .err()
            .unwrap();
        assert!(error.contains(message), "{error}");
    };
    reject(&[], &[], "no vertices");
    reject(&[[0.0; 3]; 3], &[0, 1], "multiple-of-3");
    reject(&[[0.0; 3]; 3], &[0, 1, 3], "out of bounds");
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        reject(
            &[[0., 0., 0.], [1., 0., 0.], [0., invalid, 0.]],
            &[0, 1, 2],
            "non-finite",
        );
    }
}
