use std::{fs, path::PathBuf};

use reachin_core::find_accessory_kit;
use reachin_textile::optics::{Filament, opacity_v1};

use super::*;
use crate::{StaticBody, export_package, generate_static_assets, glb::pack_glb};

fn payload<'a, 'bytes>(delivery: &'a MaterialDelivery<'bytes>) -> &'a EmbeddedMaterial<'bytes> {
    match delivery {
        MaterialDelivery::Embedded(data) => data,
        MaterialDelivery::StandardGltf { reason } => panic!("unexpected fallback: {reason}"),
    }
}

fn fallback_reason<'a>(delivery: &'a MaterialDelivery<'_>) -> &'a str {
    match delivery {
        MaterialDelivery::StandardGltf { reason } => reason,
        MaterialDelivery::Embedded(_) => panic!("expected standard glTF fallback"),
    }
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "reachin_glb_delivery_{}_{nanos}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn frozen_recipe() -> Recipe {
    Recipe::from_json(include_str!("../../../../validation/asset-v1/black.rsk.json")).unwrap()
}

fn pixel(optics: &BakedOpticsV1, [x, y]: [u32; 2]) -> [u8; 3] {
    let i = ((y * optics.width + x) * 3) as usize;
    optics.pixels_rgb[i..i + 3].try_into().unwrap()
}

fn assert_bad_metadata(bytes: &[u8]) {
    type Mutation = fn(&mut Value);
    let cases: [(&str, Mutation); 17] = [
        ("no ReachinStockings", |d| {
            d["materials"][0].as_object_mut().unwrap().remove("extras");
        }),
        ("unsupported", |d| d["materials"][0]["extras"][KEY]["schema_version"] = json!(2)),
        ("parameter range", |d| {
            d["materials"][0]["extras"][KEY]["openpbr_surface"]["coat_weight"] = json!(-1);
        }),
        ("invalid industrial material", |d| {
            d["materials"][0]["extras"][KEY]["industrial"]["derived"] = json!({});
        }),
        ("unexpected or missing", |d| {
            d["materials"][0]["extras"][KEY]["URI"] = json!("unknown");
        }),
        ("explicit tangent accessor", |d| {
            let value = &d["meshes"][0]["primitives"][0]["attributes"]["TANGENT"];
            let index = value.as_u64().unwrap() as usize;
            d["accessors"][index]["count"] = json!(1);
        }),
        ("material PNG", |d| {
            let index = d["images"][3]["bufferView"].as_u64().unwrap() as usize;
            d["bufferViews"][index]["byteLength"] = json!(8);
        }),
        ("invalid Optics V1 metadata", |d| {
            d["materials"][0]["extras"][KEY]["stocking_optics"]["stretch"] = json!("unbaked");
        }),
        ("invalid texture index", |d| {
            d["materials"][0]["extras"][KEY]["texture_bindings"]["optics"]["texture"] = json!(-1);
        }),
        ("invalid Optics V1 sampling", |d| {
            d["materials"][0]["extras"][KEY]["texture_bindings"]["optics"]["texture"] = json!(100);
        }),
        ("missing embedded image", |d| {
            let last_image = d["images"].as_array_mut().unwrap();
            last_image.pop().unwrap();
        }),
        ("texture is not an embedded PNG", |d| {
            d["images"].as_array_mut().unwrap().last_mut().unwrap()["uri"] = json!("file:///foo");
        }),
        ("image lies outside BIN", |d| {
            d["bufferViews"].as_array_mut().unwrap().last_mut().unwrap()["byteLength"] = json!(u32::MAX);
        }),
        ("invalid micro normal sampling", |d| {
            d["materials"][0]["extras"][KEY]["texture_bindings"]["micro_normal"]["texture"] =
                d["materials"][0]["extras"][KEY]["texture_bindings"]["optics"]["texture"].clone();
        }),
        ("reuse incompatible image roles", |d| {
            d["images"][4]["bufferView"] = d["images"][3]["bufferView"].clone();
        }),
        ("reuse incompatible image roles", |d| {
            let first = d["images"][3]["bufferView"].as_u64().unwrap() as usize;
            let views = d["bufferViews"].as_array_mut().unwrap();
            let second = views.len();
            views.push(views[first].clone());
            d["images"][4]["bufferView"] = json!(second);
        }),
        ("texture binding does not match", |d| {
            d["materials"][0]["extras"][KEY]["texture_bindings"]["base_color"]["texture"] = json!(2);
        }),
    ];
    let (doc, bin) = parse_glb(bytes).unwrap();
    let standard = doc["materials"][0]["pbrMetallicRoughness"].clone();
    let extensions = doc["materials"][0]["extensions"].clone();
    for (reason, mutate) in cases {
        let mut invalid = doc.clone();
        mutate(&mut invalid);
        let invalid = pack_glb(invalid, bin.to_vec());
        let parsed = read_glb_materials(&invalid).unwrap();
        assert!(fallback_reason(&parsed[0]).contains(reason), "{parsed:?}");
        let (standard_doc, binary) = parse_glb(&invalid).unwrap();
        assert_eq!(standard_doc["materials"][0]["pbrMetallicRoughness"], standard);
        assert_eq!(standard_doc["materials"][0]["extensions"], extensions);
        assert_eq!(binary, bin);
    }

    let mut invalid = bin.to_vec();
    let view = doc["images"].as_array().unwrap().last().unwrap()["bufferView"]
        .as_u64()
        .unwrap() as usize;
    let offset = doc["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
    invalid[offset] = 0;
    let bad_png = pack_glb(doc.clone(), invalid);
    assert!(
        fallback_reason(&read_glb_materials(&bad_png).unwrap()[0]).contains("missing PNG signature")
    );

    let mut mismatched = doc;
    let mut mismatched_bin = bin[..offset].to_vec();
    let different_size = crate::encode_png8(1, 1, png::ColorType::Rgb, &[140, 80, 40]).unwrap();
    mismatched["bufferViews"][view]["byteLength"] = json!(different_size.len());
    mismatched_bin.extend(different_size);
    mismatched["buffers"][0]["byteLength"] = json!(mismatched_bin.len());
    let wrong_size = pack_glb(mismatched, mismatched_bin);
    assert!(
        fallback_reason(&read_glb_materials(&wrong_size).unwrap()[0])
            .contains("size does not match base color")
    );
}

#[test]
fn v1_only_reads_bounded_linear_coverage_png() {
    let rgb = crate::encode_png8(1, 1, png::ColorType::Rgb, &[140, 80, 40]).unwrap();
    let valid = decode_optics(&rgb).unwrap();
    assert_eq!(valid.pixels_rgb, [140, 80, 40]);
    let invalid = crate::encode_png8(1, 1, png::ColorType::Rgb, &[140, 80, 120]).unwrap();
    assert_eq!(decode_optics(&invalid).unwrap_err(), "invalid Optics V1 coverage partition");
    let invalid = crate::encode_png8(1, 1, png::ColorType::Rgb, &[140, 150, 0]).unwrap();
    assert!(decode_optics(&invalid).is_err());
    let wrong_type = crate::encode_png8(1, 1, png::ColorType::Rgba, &[140, 80, 40, 255]).unwrap();
    assert!(decode_optics(&wrong_type).is_err());
    let mut tagged = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut tagged, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        encoder.write_header().unwrap().write_image_data(&[140, 80, 40]).unwrap();
    }
    assert!(decode_optics(&tagged).is_err());
    for truncated in 0..20 {
        assert!(read_glb_materials(&[0; 20][..truncated]).is_err());
    }
}

#[test]
fn frozen_package_round_trips_after_copying_each_single_glb() {
    let root = TestDirectory::new();
    let package = root.0.join("package");
    let isolated = root.0.join("isolated");
    fs::create_dir(&isolated).unwrap();
    let frozen = frozen_recipe();
    let shared = generate_static_assets(&frozen, StaticBody::Bundled).unwrap();
    let raw_optics = shared.optical_footprint.as_ref().unwrap();
    let samples: Value =
        serde_json::from_str(include_str!("../../../../validation/asset-v1/expected.json")).unwrap();
    let mut recipe = frozen;
    recipe.export.display_scene = true;
    export_package(&recipe, &package).unwrap();
    let sidecar = serde_json::from_slice::<OpenPbrSurface>(
        &fs::read(package.join("openpbr_material.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sidecar, shared.pbr);

    for filename in [
        "stocking_lod0.glb",
        "stocking_lod1.glb",
        "stocking_lod2.glb",
        crate::display_scene::DISPLAY_GLB,
    ] {
        let path = isolated.join(filename);
        fs::copy(package.join(filename), &path).unwrap();
        assert_eq!(fs::read_dir(&isolated).unwrap().count(), 1);
        let bytes = fs::read(&path).unwrap();
        let materials = read_glb_materials(&bytes).unwrap();
        let material = payload(&materials[0]);
        assert_eq!(materials.len(), 1);
        assert_eq!(material.surface, sidecar);
        assert_eq!(material.metadata["normals"]["macro_y"], "positive");
        assert_eq!(material.metadata["normals"]["micro_y"], "negative");
        assert_eq!(material.metadata["direction_basis"]["basis"], "explicit_mikktspace_core_uv");
        let optics = material.optics.as_ref().unwrap();
        assert_eq!((optics.width, optics.height), (512, 512));
        assert_eq!(optics.pixels_rgb, raw_optics.pixels_rgb);
        assert_eq!(
            material.base_color_png.unwrap(),
            fs::read(package.join("textures/BaseColor.png")).unwrap()
        );
        assert_eq!(
            material.micro_normal_png.unwrap(),
            fs::read(package.join("textures/MicroDetail_Normal.png")).unwrap()
        );
        for sample in samples["samples"].as_array().unwrap() {
            let xy: [u32; 2] = serde_json::from_value(sample["pixel"].clone()).unwrap();
            let frozen_rgb: [u8; 3] = serde_json::from_value(sample["optics_rgb8"].clone()).unwrap();
            let rgb = pixel(optics, xy);
            assert!(rgb.into_iter().zip(frozen_rgb).all(|(a, b)| a.abs_diff(b) <= 1));

            let alpha = sample["alpha8"].as_u64().unwrap() as f32 / 255.0;
            for angle in [1.0, 0.45, 0.07, -0.3] {
                let reference = opacity_v1(
                    Some(pixel(raw_optics, xy).map(|value| f32::from(value) / 255.0)),
                    alpha,
                    angle,
                    sidecar.stocking_ext.fresnel_beta,
                );
                assert_eq!(material.opacity(xy, alpha, angle), reference);
            }
        }

        let to_filament = |rgb8, surface: &OpenPbrSurface, axis| {
            Filament::from_v1(
                rgb8,
                surface.specular_ior,
                surface.specular_roughness,
                0.048,
                axis,
            )
            .unwrap()
        };
        let view = [-0.3, 0.0, 0.91_f32.sqrt()];
        let light = [0.5, 0.0, 0.75_f32.sqrt()];
        let sample = pixel(optics, [223, 405]);
        let direction = to_filament(sample, &material.surface, Some(0.0))
            .sample(view, light)
            .unwrap()
            .directional
            .unwrap();
        let reference = to_filament(pixel(raw_optics, [223, 405]), &shared.pbr, Some(0.0))
            .sample(view, light)
            .unwrap()
            .directional;
        assert_eq!(Some(direction), reference);
        assert!(
            (direction
                - to_filament(sample, &material.surface, Some(std::f32::consts::FRAC_PI_2))
                    .sample(view, light)
                    .unwrap()
                    .directional
                    .unwrap())
            .abs()
                > 0.001
        );
        assert!(
            to_filament(sample, &material.surface, None)
                .sample(view, light)
                .unwrap()
                .directional
                .is_none()
        );

        if filename == "stocking_lod0.glb" {
            assert_bad_metadata(&bytes);
        }
        let (doc, _) = parse_glb(&bytes).unwrap();
        assert_eq!(doc.get("animations").is_some(), filename == crate::display_scene::DISPLAY_GLB);
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn disabled_optics_and_distinct_accessories_keep_their_material_slots() {
    let root = TestDirectory::new();
    let mut recipe = frozen_recipe();
    recipe.export.optics_v1 = false;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.textile.coat_weight_override = Some(0.71);
    recipe.accessories = find_accessory_kit("french_garter").unwrap().accessories;
    let shared = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    export_package(&recipe, &root.0).unwrap();
    let material_sidecar: Value =
        serde_json::from_slice(&fs::read(root.0.join("accessories_openpbr.json")).unwrap()).unwrap();

    for (lod, name) in [
        (0, "stocking_lod0.glb"),
        (1, "stocking_lod1.glb"),
        (2, "stocking_lod2.glb"),
        (0, "accessories_lod0.glb"),
    ] {
        let bytes = fs::read(root.0.join(name)).unwrap();
        let (doc, _) = parse_glb(&bytes).unwrap();
        let materials = read_glb_materials(&bytes).unwrap();
        let garment = if name.starts_with("stocking") { 1 } else { 0 };
        if lod == 0 {
            assert!(materials.len() > garment);
        }
        if garment == 1 {
            let base = payload(&materials[0]);
            assert_eq!(base.surface, shared.pbr);
            assert_eq!(base.surface.coat_weight, 0.71);
            assert!(base.optics.is_none());
            assert_eq!(base.metadata["stocking_optics"]["mode"], "static_alpha_only");
            assert_eq!(base.opacity([0, 0], 0.37, 0.05), 0.37);
            assert_eq!(doc["textures"].as_array().unwrap().len(), 4);
        }
        let meshes = doc["meshes"].as_array().unwrap();
        let parts = match lod {
            0 => &shared.assets.accessories_lod0,
            1 => &shared.assets.accessories_lod1,
            _ => &shared.assets.accessories_lod2,
        };
        let slots = parts
            .iter()
            .zip(&shared.accessory_materials[lod])
            .filter(|(part, _)| !part.mesh.vertices.is_empty() && !part.mesh.indices.is_empty());
        assert_eq!(materials.len() - garment, slots.clone().count());
        for (j, (part, expected)) in slots.enumerate() {
            let index = garment + j;
            let material = payload(&materials[index]);
            assert_eq!(material.metadata["role"], "accessory");
            assert_eq!(
                material.metadata["direction_basis"]["basis"],
                "explicit_procedural_core_uv"
            );
            assert_eq!(material.metadata["stocking_optics"]["mode"], "not_applicable");
            assert!(material.optics.is_none() && material.base_color_png.is_none());
            assert_eq!(&material.surface, expected);
            assert_eq!(meshes[index]["primitives"][0]["material"], index);
            assert_eq!(meshes[index]["name"], part.mesh.name.as_str());
            if lod == 0 {
                let entry = material_sidecar
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|entry| entry["name"] == part.mesh.name.as_str())
                    .unwrap();
                assert_eq!(
                    material.surface,
                    serde_json::from_value::<OpenPbrSurface>(entry["openpbr"].clone()).unwrap()
                );
            }
        }
    }

    let png = crate::encode_png(&shared.textures.base_color).unwrap();
    let legacy = crate::glb::try_build_glb(
        shared.lods[0].mesh(),
        &shared.skeleton,
        &shared.pbr,
        false,
        &png,
        &png,
        &png,
    )
    .unwrap();
    assert_eq!(
        fallback_reason(&read_glb_materials(&legacy).unwrap()[0]),
        "no ReachinStockings material payload"
    );
}
