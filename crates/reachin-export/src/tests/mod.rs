use super::*;
use reachin_body::ImportedBodyMesh;
use reachin_core::find_preset;
use reachin_geometry::{generate_stocking_assets, generate_stocking_assets_for_body};

mod package;

#[test]
fn static_render_budget_is_reported_without_changing_default_or_baked_output() {
    use reachin_core::render_budget::{RenderTriangleBudget, RenderTriangleCount};

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.silhouette.thigh_squish = 0.38;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    let root = std::env::temp_dir()
        .join(format!("reachin_render_budget_{}", std::process::id()));
    let legacy = root.join("legacy");
    let null = root.join("null");
    let original = root.join("explicit_original");
    let refined = root.join("refined");
    let rejected = root.join("rejected");

    let legacy_report = export_package(&recipe, &legacy).unwrap();
    let mut json = serde_json::to_value(&recipe).unwrap();
    assert!(json["export"].get("render_triangle_budget").is_none());
    json["export"]["render_triangle_budget"] = serde_json::Value::Null;
    let null_recipe: Recipe = serde_json::from_value(json).unwrap();
    assert_eq!(null_recipe, recipe);
    export_package(&null_recipe, &null).unwrap();

    recipe.export.render_triangle_budget = Some(RenderTriangleBudget::Original {});
    let original_report = export_package(&recipe, &original).unwrap();
    assert_eq!(original_report.lod0_tris, legacy_report.lod0_tris);
    let receipt = original_report.render_triangle_budget.unwrap();
    assert_eq!(receipt.target_triangles, legacy_report.lod0_tris);
    assert_eq!(receipt.actual_triangles, legacy_report.lod0_tris);
    assert_eq!(receipt.shortfall, None);
    recipe.export.render_triangle_budget = Some(RenderTriangleBudget::Fourfold {});
    let refined_report = export_package(&recipe, &refined).unwrap();
    assert_eq!(refined_report.lod0_quads, 0);
    assert_eq!(refined_report.lod0_tris, legacy_report.lod0_tris * 4);
    assert_eq!(legacy_report.files.len(), refined_report.files.len());

    let read_json = |dir: &Path| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
    };
    let mut coarse_contact = read_json(&legacy)["static_contact_lod0"].clone();
    assert!(coarse_contact.is_object());
    coarse_contact["geometry_basis"] = serde_json::json!("original_fitted_lod0");
    let refined_manifest = read_json(&refined);
    assert_eq!(refined_manifest["static_contact_lod0"], coarse_contact);
    assert_eq!(refined_manifest["lod_budgets"]["lod0_tris"], refined_report.lod0_tris);
    assert_eq!(refined_manifest["obj_topology"]["triangles"], refined_report.lod0_tris);
    assert_eq!(refined_manifest["style_topology"]["lod0_weld_basis"], "inherited_original_dyadic");
    assert!(refined_manifest["style_topology"]["lod0_proximity_diagnostic"].is_object());
    assert_eq!(
        refined_manifest["render_triangle_budget"],
        serde_json::json!(refined_report.render_triangle_budget.unwrap()),
    );
    let glb = fs::read(refined.join("stocking_lod0.glb")).unwrap();
    let (document, bytes) = read_glb_json(&glb);
    let prim = &document["meshes"][0]["primitives"][0];
    let count = |accessor: &serde_json::Value| -> usize {
        document["accessors"][accessor.as_u64().unwrap() as usize]["count"]
            .as_u64().unwrap() as usize
    };
    assert_eq!(count(&prim["indices"]), refined_report.lod0_tris * 3);
    let vertices = count(&prim["attributes"]["POSITION"]);
    // Read the real written OBJ and compare every position, UV, normal and face
    // against the exact prepared static mesh/GLB. Six-decimal legacy output
    // would lose the small refined edges.
    let obj_text = fs::read_to_string(refined.join("stocking_subd.obj")).unwrap();
    let read_attr = |prefix: &str| -> Vec<f32> {
        obj_text.lines().filter_map(|line| line.strip_prefix(prefix))
            .flat_map(|line| line.split_whitespace().map(|s| s.parse::<f32>().unwrap()))
            .collect()
    };
    for (prefix, attribute) in [("v ", "POSITION"), ("vn ", "NORMAL"), ("vt ", "TEXCOORD_0")] {
        let mut actual = read_attr(prefix);
        if attribute == "TEXCOORD_0" {
            for uv in actual.as_chunks_mut::<2>().0 {
                uv[1] = 1.0 - uv[1];
            }
        }
        let expected = read_glb_attribute(&document, bytes, &prim["attributes"][attribute]);
        assert_eq!(actual, expected, "refined OBJ {attribute} did not round-trip");
    }
    let obj_faces: Vec<u32> = obj_text.lines().filter_map(|line| line.strip_prefix("f "))
        .flat_map(|line| {
            let corners: Vec<_> = line.split_whitespace()
                .map(|s| {
                    let ids: Vec<u32> = s.split('/').map(|id| id.parse().unwrap()).collect();
                    assert_eq!(ids, vec![ids[0]; 3]);
                    ids[0] - 1
                })
                .collect();
            assert_eq!(corners.len(), 3);
            corners
        })
        .collect();
    let positions = read_attr("v ");
    let uv = read_attr("vt ");
    assert_eq!(positions.len(), vertices * 3);
    assert_eq!(uv.len(), vertices * 2);
    assert_eq!(obj_faces.len(), count(&prim["indices"]));
    for ids in obj_faces.as_chunks::<3>().0 {
        let [p0, p1, p2] = ids.map(|id| {
            let i = id as usize * 3;
            glam::DVec3::new(f64::from(positions[i]), f64::from(positions[i+1]), f64::from(positions[i+2]))
        });
        assert!((p1-p0).cross(p2-p0).length_squared() > 0.0);
        let [a, b, c] = ids.map(|id| {
            let i = id as usize * 2;
            glam::DVec2::new(f64::from(uv[i]), f64::from(uv[i+1]))
        });
        assert_ne!((b-a).perp_dot(c-a), 0.0);
    }
    let glb_faces: Vec<_> = glb_accessor_bytes(&document, bytes, &prim["indices"])
        .as_chunks::<4>().0.iter().map(|&bytes| u32::from_le_bytes(bytes)).collect();
    assert_eq!(obj_faces, glb_faces);
    let tangent = read_glb_attribute(&document, bytes, &prim["attributes"]["TANGENT"]);
    assert_eq!(tangent.len(), 4 * vertices);
    assert!(tangent.as_chunks::<4>().0.iter().all(|t| matches!(t[3], -1.0 | 1.0)));
    for key in ["POSITION", "NORMAL", "TANGENT"] {
        let delta = read_glb_attribute(&document, bytes, &prim["targets"][0][key]);
        assert_eq!(delta.len(), 3 * vertices);
        assert!(delta.iter().all(|v| v.is_finite()));
        assert!(delta.iter().any(|v| v.abs() > 1e-5), "{key}");
    }

    for file in legacy_report.files {
        let relative = file.strip_prefix(&legacy).unwrap();
        let legacy_bytes = fs::read(&file).unwrap();
        assert_eq!(legacy_bytes, fs::read(null.join(relative)).unwrap(), "{relative:?}");
        if ["manifest.json", "recipe.rsk.json"].iter().any(|&p| relative == Path::new(p)) {
            continue;
        }
        assert_eq!(legacy_bytes, fs::read(original.join(relative)).unwrap(), "{relative:?}");
        if ["stocking_lod0.glb", "stocking_subd.obj"].iter().any(|&p| relative == Path::new(p)) {
            continue;
        }
        assert_eq!(legacy_bytes, fs::read(refined.join(relative)).unwrap(), "{relative:?}");
    }
    recipe.export.render_triangle_budget = Some(RenderTriangleBudget::Custom {
        triangles: RenderTriangleCount::try_from(1).unwrap(),
    });
    assert!(export_package(&recipe, &rejected).unwrap_err().starts_with("render_triangle_budget: "));
    assert!(!rejected.exists(), "invalid request wrote a partial package");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn optics_v1_is_bounded_before_writing() {
    let mut recipe = Recipe::default();
    assert!(!recipe.export.optics_v1);
    for resolution in [256, 512, 1024, 2048, 4096] {
        recipe.export.macro_resolution = resolution;
        assert!(validate_optics_v1_resolution(&recipe.export).is_ok());
    }

    recipe.export.optics_v1 = true;
    for resolution in [256, 512, 768, 1024] {
        recipe.export.macro_resolution = resolution;
        assert!(validate_optics_v1_resolution(&recipe.export).is_ok());
    }

    let dir =
        std::env::temp_dir().join(format!("reachin_optics_v1_oversize_{}", std::process::id()));
    for resolution in [MAX_OPTICS_V1_RESOLUTION + 1, 2048, 4096] {
        recipe.export.macro_resolution = resolution;
        let message = validate_optics_v1_resolution(&recipe.export).unwrap_err();
        assert_eq!(
            message,
            "Optics V1 (--optics-v1 or export.optics_v1) requires a macro resolution <= 1024"
        );
        assert!(!dir.exists());
        let invalid = recipe.clone();
        assert_eq!(export_package(&recipe, &dir).unwrap_err(), message);
        assert_eq!(recipe, invalid);
        assert!(!dir.exists());
    }
}

#[test]
fn optics_v1_legacy_recipe_defaults_to_disabled() {
    let mut json = serde_json::to_value(Recipe::default()).unwrap();
    json["export"]["macro_resolution"] = serde_json::json!(4096);
    json["export"].as_object_mut().unwrap().remove("optics_v1");
    let legacy: Recipe = serde_json::from_value(json).unwrap();
    assert!(!legacy.export.optics_v1);
    assert_eq!(legacy.export.macro_resolution, 4096);
    assert!(validate_optics_v1_resolution(&legacy.export).is_ok());
}

#[test]
fn optics_v1_adds_a_linear_rgb8_map_without_changing_standard_assets() {
    let mut recipe = find_preset("ripped_fishnet_punk").unwrap();
    recipe.silhouette.lace_welt = true;
    recipe.textile.damage_runs = 0.42;
    recipe.textile.damage_seed = 17;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let root =
        std::env::temp_dir().join(format!("reachin_optics_v1_parity_{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let legacy = root.join("legacy");
    let optical = root.join("optical");
    let legacy_report = export_package(&recipe, &legacy).unwrap();
    recipe.export.optics_v1 = true;
    let optical_report = export_package(&recipe, &optical).unwrap();

    let map = Path::new("textures/OpticsV1.png");
    assert!(!legacy.join(map).exists());
    assert_eq!(optical_report.files.len(), legacy_report.files.len() + 1);
    let decoder = png::Decoder::new(std::io::Cursor::new(fs::read(optical.join(map)).unwrap()));
    let reader = decoder.read_info().unwrap();
    let info = reader.info();
    assert_eq!((info.width, info.height), (256, 256));
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    assert!(info.srgb.is_none());

    for file in legacy_report.files {
        let relative = file.strip_prefix(&legacy).unwrap();
        if relative != Path::new("manifest.json") && relative != Path::new("recipe.rsk.json") {
            let before = fs::read(&file).unwrap();
            let after = fs::read(optical.join(relative)).unwrap();
            if relative.extension().is_some_and(|ext| ext == "glb")
                && relative != Path::new("accessories_lod0.glb")
            {
                let (before, before_bin) = read_glb_json(&before);
                let (mut after, after_bin) = read_glb_json(&after);
                assert!(after_bin.starts_with(before_bin), "{relative:?}");
                for field in ["bufferViews", "images", "textures", "samplers"] {
                    after[field].as_array_mut().unwrap().pop().unwrap();
                }
                after["buffers"] = before["buffers"].clone();
                after["materials"][0]["extras"] = before["materials"][0]["extras"].clone();
                assert_eq!(before, after, "{relative:?}");
            } else {
                assert_eq!(before, after, "{relative:?}");
            }
        }
    }

    let read_recipe = |dir: &Path| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.join("recipe.rsk.json")).unwrap()).unwrap()
    };
    let original_recipe = read_recipe(&legacy);
    let mut emitted_recipe = read_recipe(&optical);
    assert_eq!(
        emitted_recipe["export"].as_object_mut().unwrap().remove("optics_v1"),
        Some(serde_json::Value::Bool(true))
    );
    assert_eq!(original_recipe, emitted_recipe);

    let read_manifest = |dir: &Path| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
    };
    let original = read_manifest(&legacy);
    let mut emitted = read_manifest(&optical);
    let descriptor = emitted.as_object_mut().unwrap().remove("optics").unwrap();
    assert_eq!(descriptor["version"], 1);
    assert_eq!(descriptor["file"], "textures/OpticsV1.png");
    assert_eq!(descriptor["encoding"], "linear_rgb8");
    let files = emitted["files"].as_array_mut().unwrap();
    let count = files.len();
    files.retain(|name| name != "textures/OpticsV1.png");
    assert_eq!(files.len(), count - 1);
    assert_eq!(emitted, original);
    fs::remove_dir_all(&root).unwrap();
}

fn assert_weighted_sheen_only(
    legacy: &[u8],
    weighted: &[u8],
    pbr: &OpenPbrSurface,
) {
    let (legacy, legacy_bin) = read_glb_json(legacy);
    let (mut weighted, weighted_bin) = read_glb_json(weighted);
    assert!(legacy_bin == weighted_bin, "GLB binary payload changed");
    assert!(weighted.get("extensionsRequired").is_none());
    let original = &legacy["materials"][0]["extensions"]["KHR_materials_sheen"];
    let updated = &mut weighted["materials"][0]["extensions"]["KHR_materials_sheen"];
    let color = pbr.fuzz_color.map(|c| c.clamp(0.0, 1.0));
    let factor = color.map(|c| c * pbr.fuzz_weight.clamp(0.0, 1.0));
    assert_eq!(original["sheenColorFactor"], serde_json::json!(color));
    for (a, b) in updated["sheenColorFactor"]
        .as_array()
        .unwrap()
        .iter()
        .zip(factor)
    {
        assert!((a.as_f64().unwrap() - f64::from(b)).abs() < 1e-15);
    }
    assert_eq!(updated["sheenRoughnessFactor"], original["sheenRoughnessFactor"]);
    updated["sheenColorFactor"] = original["sheenColorFactor"].clone();
    assert_eq!(weighted, legacy);
}

#[test]
fn weighted_gltf_sheen_maps_canonical_fuzz_for_every_weave_and_lod() {
    use reachin_core::WeaveType;
    let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let mut recipe = Recipe::default();
    let mesh = reachin_geometry::generate_stocking_assets_for_body(&recipe, body.as_ref());
    let lods = [&mesh.lod0, &mesh.lod1, &mesh.lod2]
        .map(|mesh| glb::PreparedGlb::new(mesh, None, false).unwrap());
    let png = encode_png(&BakedImage {
        width: 1,
        height: 1,
        pixels: vec![128, 128, 255, 255],
    })
    .unwrap();
    for weave in WeaveType::ALL {
        recipe.textile.weave_type = weave;
        let mut previous = [0.0; 3];
        for sheen in [0.0, 0.2, 0.45, 1.0] {
            recipe.textile.sheen = sheen;
            let pbr = OpenPbrSurface::from_recipe(&recipe);
            let factor = pbr.fuzz_color.map(|c| c * pbr.fuzz_weight);
            assert!(factor.iter().zip(previous).all(|(&a, b)| a >= b));
            if sheen == 0.0 {
                let expected = if weave == WeaveType::OpaqueVelvet {
                    (0.55 * recipe.industrial.optical_profile().fuzz_mult).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                assert!((pbr.fuzz_weight - expected).abs() < 1e-6);
                if expected == 0.0 {
                    assert_eq!(factor, [0.0; 3]);
                }
            }
            previous = factor;
            for lod in &lods {
                let legacy = lod.build(
                    body.skeleton(), &pbr, glb::SheenMapping::LegacyTint, &png, &png, &png,
                );
                let weighted = lod.build(
                    body.skeleton(), &pbr, glb::SheenMapping::WeightedFuzz, &png, &png, &png,
                );
                assert_weighted_sheen_only(&legacy, &weighted, &pbr);
            }
        }
    }

    let mut pbr = OpenPbrSurface::from_recipe(&recipe);
    pbr.fuzz_color = [-0.1, 0.25, 1.2];
    for weight in [-0.2, 1.3] {
        pbr.fuzz_weight = weight;
        let legacy = lods[0].build(
            body.skeleton(), &pbr, glb::SheenMapping::LegacyTint, &png, &png, &png,
        );
        let weighted = lods[0].build(
            body.skeleton(), &pbr, glb::SheenMapping::WeightedFuzz, &png, &png, &png,
        );
        assert_weighted_sheen_only(&legacy, &weighted, &pbr);
    }
}

#[test]
fn weighted_gltf_sheen_changes_only_glb_factor_and_opt_in_metadata() {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.require_style_topology = true;
    let root = std::env::temp_dir()
        .join(format!("reachin_glb_sheen_parity_{}", std::process::id()));
    fs::create_dir(&root).unwrap();

    for optics in [false, true] {
        recipe.export.optics_v1 = optics;
        recipe.export.gltf_weighted_sheen = false;
        let legacy = root.join(format!("legacy-{optics}"));
        let old = export_package(&recipe, &legacy).unwrap();
        recipe.export.gltf_weighted_sheen = true;
        let weighted = root.join(format!("weighted-{optics}"));
        let new = export_package(&recipe, &weighted).unwrap();
        assert_eq!(old.files.len(), new.files.len());

        let pbr = OpenPbrSurface::from_recipe(&recipe);
        for file in old.files {
            let relative = file.strip_prefix(&legacy).unwrap();
            let original = fs::read(&file).unwrap();
            let updated = fs::read(weighted.join(relative)).unwrap();
            match relative.to_str().unwrap() {
                "recipe.rsk.json" => {
                    let old: serde_json::Value = serde_json::from_slice(&original).unwrap();
                    let mut new: serde_json::Value = serde_json::from_slice(&updated).unwrap();
                    assert_eq!(
                        new["export"].as_object_mut().unwrap().remove("gltf_weighted_sheen"),
                        Some(serde_json::Value::Bool(true)),
                    );
                    assert_eq!(old, new);
                }
                "manifest.json" => {
                    let old: serde_json::Value = serde_json::from_slice(&original).unwrap();
                    let mut new: serde_json::Value = serde_json::from_slice(&updated).unwrap();
                    assert_eq!(
                        new.as_object_mut().unwrap().remove("glb_sheen_mapping"),
                        Some(serde_json::json!({"version": 1, "mode": "weighted_fuzz_color"})),
                    );
                    assert_eq!(old, new);
                }
                name if name.ends_with(".glb") => {
                    assert_weighted_sheen_only(&original, &updated, &pbr);
                }
                name => assert!(original == updated, "{name} changed"),
            }
        }
    }
    fs::remove_dir_all(&root).unwrap();
}

fn create_test_scratch_directory(
    parent: &Path,
    stem: &str,
    next: &std::sync::atomic::AtomicU64,
) -> std::io::Result<PathBuf> {
    use std::{io::ErrorKind, sync::atomic::Ordering};

    loop {
        let id = next.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{stem}-{id}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn base_coat_test_scratch() -> PathBuf {
    use std::{
        sync::atomic::AtomicU64,
        time::{SystemTime, UNIX_EPOCH},
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let stem = format!("reachin_base_coat_parity_{}-{stamp}", std::process::id());
    create_test_scratch_directory(&std::env::temp_dir(), &stem, &NEXT).unwrap()
}

#[test]
fn base_coat_scratch_preserves_existing_paths() {
    use std::{io::ErrorKind, sync::atomic::{AtomicU64, Ordering}};

    let parent = base_coat_test_scratch();
    let existing_dir = parent.join("fixture-0");
    let existing_file = parent.join("fixture-1");
    fs::create_dir(&existing_dir).unwrap();
    fs::write(existing_dir.join("sentinel"), b"existing directory data").unwrap();
    fs::write(&existing_file, b"existing file data").unwrap();

    let next = AtomicU64::new(0);
    let first = create_test_scratch_directory(&parent, "fixture", &next).unwrap();
    let second = create_test_scratch_directory(&parent, "fixture", &next).unwrap();
    assert_eq!(first, parent.join("fixture-2"));
    assert_eq!(second, parent.join("fixture-3"));
    fs::remove_dir_all(&first).unwrap();
    fs::remove_dir_all(&second).unwrap();
    assert_eq!(fs::read(existing_dir.join("sentinel")).unwrap(), b"existing directory data");
    assert_eq!(fs::read(&existing_file).unwrap(), b"existing file data");

    let rejected = AtomicU64::new(0);
    let error = create_test_scratch_directory(&existing_file, "fixture", &rejected).unwrap_err();
    assert_ne!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(rejected.load(Ordering::Relaxed), 1);
    fs::remove_dir_all(&parent).unwrap();
}

#[test]
fn independent_base_coat_changes_only_material_weight_and_recipe() {
    use reachin_core::WeaveType;

    let root = base_coat_test_scratch();
    let cases = [
        (WeaveType::PlainSheerNylon, false, false, false),
        (WeaveType::MicroRib, true, false, false),
        (WeaveType::Fishnet, false, true, false),
        (WeaveType::OpaqueVelvet, true, true, false),
        (WeaveType::PlainSheerNylon, true, true, true),
    ];
    std::thread::scope(|scope| {
        let handles: Vec<_> = cases
            .into_iter()
            .map(|(weave, optics, weighted_sheen, lace)| {
                let root = &root;
                scope.spawn(move || {
                    let mut recipe = find_preset("sheer_20d_black").unwrap();
                    recipe.silhouette.s_end = 0.62;
                    recipe.silhouette.lace_welt = lace;
                    recipe.silhouette.back_seam = lace;
                    recipe.textile.weave_type = weave;
                    recipe.export.macro_resolution = 256;
                    recipe.export.micro_resolution = 64;
                    recipe.export.optics_v1 = optics;
                    recipe.export.gltf_weighted_sheen = weighted_sheen;
                    recipe.export.require_style_topology = true;

                    let fixture = root.join(format!("{weave:?}-{lace}"));
                    let auto_dir = fixture.join("auto");
                    let auto = OpenPbrSurface::from_recipe(&recipe);
                    let baseline = export_package(&recipe, &auto_dir).unwrap();
                    let coat_input = |weight: f32| {
                        format!("<input name=\"coat_weight\" type=\"float\" value=\"{weight:.3}\" />")
                    };
                    for weight in [0.0, 0.25, 0.5, 1.0] {
                        recipe.textile.coat_weight_override = Some(weight);
                        let manual_dir = fixture.join(format!("{weight}"));
                        let manual = export_package(&recipe, &manual_dir).unwrap();
                        assert_eq!(baseline.files.len(), manual.files.len());
                        let mut expected = auto.clone();
                        expected.coat_weight = weight;

                        for file in &baseline.files {
                            let relative = file.strip_prefix(&auto_dir).unwrap();
                            let old = fs::read(file).unwrap();
                            let new = fs::read(manual_dir.join(relative)).unwrap();
                            match relative.to_str().unwrap() {
                                "recipe.rsk.json" => {
                                    let original: serde_json::Value = serde_json::from_slice(&old).unwrap();
                                    let mut updated: serde_json::Value = serde_json::from_slice(&new).unwrap();
                                    assert_eq!(
                                        updated["textile"].as_object_mut().unwrap().remove("coat_weight_override"),
                                        Some(serde_json::json!(weight)),
                                    );
                                    assert_eq!(updated, original);
                                }
                                "openpbr_material.json" => {
                                    let updated: OpenPbrSurface = serde_json::from_slice(&new).unwrap();
                                    assert_eq!(updated, expected);
                                }
                                "stocking.mtlx" => {
                                    let original = std::str::from_utf8(&old).unwrap();
                                    assert_eq!(original.matches(&coat_input(auto.coat_weight)).count(), 1);
                                    assert_eq!(
                                        std::str::from_utf8(&new).unwrap(),
                                        original.replace(&coat_input(auto.coat_weight), &coat_input(weight)),
                                    );
                                }
                                path if path.ends_with(".glb") => {
                                    let (original, original_bin) = read_glb_json(&old);
                                    let (mut updated, updated_bin) = read_glb_json(&new);
                                    assert!(updated_bin == original_bin, "GLB binary payload changed");
                                    let clearcoat = &mut updated["materials"][0]["extensions"]["KHR_materials_clearcoat"];
                                    assert_eq!(clearcoat["clearcoatFactor"], serde_json::json!(weight));
                                    clearcoat["clearcoatFactor"] = original["materials"][0]["extensions"]
                                        ["KHR_materials_clearcoat"]["clearcoatFactor"].clone();
                                    let embedded = &mut updated["materials"][0]["extras"][glb_material::KEY]
                                        ["openpbr_surface"];
                                    assert_eq!(
                                        serde_json::from_value::<OpenPbrSurface>(embedded.clone()).unwrap(),
                                        expected
                                    );
                                    embedded["coat_weight"] = serde_json::json!(auto.coat_weight);
                                    assert_eq!(updated, original);
                                }
                                path => assert!(new == old, "{path} changed"),
                            }
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn independent_specular_weight_changes_only_main_material_and_recipe() {
    let root = std::env::temp_dir().join(format!(
        "reachin_specular_weight_parity_{}", std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    recipe.textile.coat_weight_override = Some(0.3);
    recipe.textile.specular_roughness_override = Some(0.55);

    let auto_dir = root.join("auto");
    let baseline = export_package(&recipe, &auto_dir).unwrap();
    let compiled = OpenPbrSurface::from_recipe(&recipe);
    for weight in [0.0, 0.25, 0.5, 1.0] {
        recipe.textile.specular_weight_override = Some(weight);
        let dest = root.join(weight.to_string());
        export_package(&recipe, &dest).unwrap();
        let mut expected = compiled.clone();
        expected.specular_weight = weight;
        for path in &baseline.files {
            let rel = path.strip_prefix(&auto_dir).unwrap();
            let original = fs::read(path).unwrap();
            let candidate = fs::read(dest.join(rel)).unwrap();
            match rel.to_str().unwrap() {
                "recipe.rsk.json" => {
                    let auto: serde_json::Value = serde_json::from_slice(&original).unwrap();
                    let mut actual: serde_json::Value = serde_json::from_slice(&candidate).unwrap();
                    assert_eq!(
                        actual["textile"].as_object_mut().unwrap().remove("specular_weight_override"),
                        Some(serde_json::json!(weight)),
                    );
                    assert_eq!(actual, auto);
                }
                "openpbr_material.json" => {
                    let actual: OpenPbrSurface = serde_json::from_slice(&candidate).unwrap();
                    assert_eq!(actual, expected);
                }
                "stocking.mtlx" => {
                    let old = std::str::from_utf8(&original).unwrap();
                    let actual = std::str::from_utf8(&candidate).unwrap();
                    let input = "<input name=\"specular_weight\" type=\"float\" value=\"1.000\" />";
                    assert_eq!(old.matches(input).count(), 1);
                    assert_eq!(actual, old.replace(
                        input, &format!("<input name=\"specular_weight\" type=\"float\" value=\"{weight:.3}\" />")
                    ));
                }
                name if name.ends_with(".glb") => {
                    let (before, binary) = read_glb_json(&original);
                    let (mut after, new_binary) = read_glb_json(&candidate);
                    assert_eq!(binary, new_binary, "GLB binary payload changed");
                    let surface = &mut after["materials"][0]["extras"][glb_material::KEY]["openpbr_surface"];
                    assert_eq!(serde_json::from_value::<OpenPbrSurface>(surface.clone()).unwrap(), expected);
                    surface["specular_weight"] = serde_json::json!(1.0);
                    if weight != 1.0 {
                        assert_eq!(
                            after["materials"][0]["extensions"].as_object_mut().unwrap().remove("KHR_materials_specular"),
                            Some(serde_json::json!({"specularFactor": weight})),
                        );
                        assert_eq!(after["extensionsUsed"].as_array_mut().unwrap().pop(),
                            Some(serde_json::json!("KHR_materials_specular")));
                    }
                    assert_eq!(after, before);
                }
                name => assert!(original == candidate, "{name} changed"),
            }
        }
    }
    let missing = root.join("invalid");
    for invalid in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        recipe.textile.specular_weight_override = Some(invalid);
        let error = export_package(&recipe, &missing).unwrap_err();
        assert!(error.contains("specular_weight_override"), "{error}");
        assert!(!missing.exists());
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn independent_coat_roughness_changes_only_coating_and_recipe() {
    let root = std::env::temp_dir().join(format!(
        "reachin_coat_roughness_parity_{}", std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    recipe.textile.coat_weight_override = Some(0.3);
    recipe.textile.specular_weight_override = Some(0.4);
    recipe.textile.specular_roughness_override = Some(0.55);

    let auto_dir = root.join("auto");
    let baseline = export_package(&recipe, &auto_dir).unwrap();
    let compiled = OpenPbrSurface::from_recipe(&recipe);
    let coat_input = |roughness: f32| format!(
        "<input name=\"coat_roughness\" type=\"float\" value=\"{roughness:.3}\" />"
    );
    for roughness in [0.0, 0.2, 0.5, 0.8, 1.0] {
        recipe.textile.coat_roughness_override = Some(roughness);
        let dest = root.join(roughness.to_string());
        export_package(&recipe, &dest).unwrap();
        let mut expected = compiled.clone();
        expected.coat_roughness = roughness;
        for path in &baseline.files {
            let rel = path.strip_prefix(&auto_dir).unwrap();
            let before = fs::read(path).unwrap();
            let after = fs::read(dest.join(rel)).unwrap();
            match rel.to_str().unwrap() {
                "recipe.rsk.json" => {
                    let auto: serde_json::Value = serde_json::from_slice(&before).unwrap();
                    let mut actual: serde_json::Value = serde_json::from_slice(&after).unwrap();
                    let exported = actual["textile"].as_object_mut().unwrap()
                        .remove("coat_roughness_override").unwrap();
                    assert_eq!(serde_json::from_value::<f32>(exported).unwrap(), roughness);
                    assert_eq!(actual, auto);
                }
                "openpbr_material.json" => {
                    let actual: OpenPbrSurface = serde_json::from_slice(&after).unwrap();
                    assert_eq!(actual, expected);
                }
                "stocking.mtlx" => {
                    let original = std::str::from_utf8(&before).unwrap();
                    assert_eq!(original.matches(&coat_input(compiled.coat_roughness)).count(), 1);
                    assert_eq!(std::str::from_utf8(&after).unwrap(), original.replace(
                        &coat_input(compiled.coat_roughness), &coat_input(roughness)
                    ));
                }
                name if name.ends_with(".glb") => {
                    let (original, old_bin) = read_glb_json(&before);
                    let (mut actual, new_bin) = read_glb_json(&after);
                    assert_eq!(old_bin, new_bin, "GLB binary payload changed");
                    let coat = &mut actual["materials"][0]["extensions"]["KHR_materials_clearcoat"];
                    assert_eq!(serde_json::from_value::<f32>(coat["clearcoatRoughnessFactor"].clone()).unwrap(), roughness);
                    coat["clearcoatRoughnessFactor"] = original["materials"][0]["extensions"]
                        ["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"].clone();
                    let surface = &mut actual["materials"][0]["extras"][glb_material::KEY]["openpbr_surface"];
                    assert_eq!(serde_json::from_value::<OpenPbrSurface>(surface.clone()).unwrap(), expected);
                    surface["coat_roughness"] = original["materials"][0]["extras"]
                        [glb_material::KEY]["openpbr_surface"]["coat_roughness"].clone();
                    assert_eq!(actual, original);
                }
                name => assert!(before == after, "{name} changed"),
            }
        }
    }
    let missing = root.join("invalid");
    for invalid in [-0.1, 1.1, f32::INFINITY, f32::NAN] {
        recipe.textile.coat_roughness_override = Some(invalid);
        let error = export_package(&recipe, &missing).unwrap_err();
        assert!(error.contains("coat_roughness_override"), "{error}");
        assert!(!missing.exists());
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn invalid_programmatic_coat_override_is_rejected_before_writes() {
    let mut recipe = Recipe::default();
    let root = std::env::temp_dir()
        .join(format!("reachin_base_coat_invalid_{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let missing = root.join("missing");
    let existing = root.join("existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep"), b"unchanged").unwrap();
    for value in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        recipe.textile.coat_weight_override = Some(value);
        for out in [&missing, &existing] {
            let error = export_package(&recipe, out).unwrap_err();
            assert!(error.contains("coat_weight_override"), "{error}");
        }
        assert!(!missing.exists());
        assert_eq!(fs::read(existing.join("keep")).unwrap(), b"unchanged");
        assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn garment_stretch_averages_rings_and_interpolates_missing_rows() {
    use bytemuck::Zeroable;
    let vertices =
        [(0.75, 2.0), (0.25, 1.0), (0.25, 1.5)].map(|(s_param, stretch)| GarmentVertex {
            s_param,
            stretch,
            ..GarmentVertex::zeroed()
        });
    let sample = garment_stretch(&vertices);
    assert_eq!(sample(0.0), 1.25);
    assert_eq!(sample(0.25), 1.25);
    assert_eq!(sample(0.5), 1.625);
    assert_eq!(sample(1.0), 2.0);
    assert_eq!(garment_stretch(&[])(0.5), 1.0);
}

fn accessor_element_size(component_type: u64, acc_type: &str) -> usize {
    let comp_bytes = match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => panic!("unexpected componentType: {other}"),
    };
    let components = match acc_type {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => panic!("unexpected accessor type: {other}"),
    };
    comp_bytes * components
}

fn read_glb_json(glb: &[u8]) -> (serde_json::Value, &[u8]) {
    let json_end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    (
        serde_json::from_slice(&glb[20..json_end]).unwrap(),
        &glb[json_end + 8..],
    )
}

fn glb_accessor_bytes<'a>(
    gltf: &serde_json::Value,
    bin: &'a [u8],
    index: &serde_json::Value,
) -> &'a [u8] {
    let accessor = &gltf["accessors"][index.as_u64().unwrap() as usize];
    let view = &gltf["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
    let offset = view["byteOffset"].as_u64().unwrap() as usize;
    let length = view["byteLength"].as_u64().unwrap() as usize;
    &bin[offset..offset + length]
}

fn read_glb_attribute(
    gltf: &serde_json::Value,
    bin: &[u8],
    index: &serde_json::Value,
) -> Vec<f32> {
    let accessor = &gltf["accessors"][index.as_u64().unwrap() as usize];
    assert_eq!(accessor["componentType"], 5126);
    glb_accessor_bytes(gltf, bin, index)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&bytes| f32::from_le_bytes(bytes))
        .collect()
}

fn assert_oriented_glb_corners(
    gltf: &serde_json::Value,
    bin: &[u8],
    mesh: &reachin_geometry::GeneratedMesh,
) -> Vec<u32> {
    let primitive = &gltf["meshes"][0]["primitives"][0];
    let indices: Vec<_> = glb_accessor_bytes(gltf, bin, &primitive["indices"])
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&bytes| u32::from_le_bytes(bytes))
        .collect();
    assert_eq!(indices.len(), mesh.indices.len());
    let attrs = [
        "POSITION",
        "NORMAL",
        "TEXCOORD_0",
        "JOINTS_0",
        "WEIGHTS_0",
        "TANGENT",
    ]
    .map(|name| {
        (
            name,
            glb_accessor_bytes(gltf, bin, &primitive["attributes"][name]),
        )
    });
    let reference = tangent_domains::corner_tangents(mesh).unwrap();
    for (corner, (&source, &destination)) in mesh.indices.iter().zip(&indices).enumerate() {
        let src = &mesh.vertices[source as usize];
        let uv = [src.uv[0], 1.0 - src.uv[1]];
        for ((name, bytes), expected) in attrs.iter().zip([
            bytemuck::bytes_of(&src.position),
            bytemuck::bytes_of(&src.normal),
            bytemuck::bytes_of(&uv),
            bytemuck::bytes_of(&src.joints),
            bytemuck::bytes_of(&src.weights),
            bytemuck::bytes_of(&reference[corner]),
        ]) {
            let offset = destination as usize * expected.len();
            assert_eq!(
                &bytes[offset..offset + expected.len()],
                expected,
                "{name} corner {corner}"
            );
        }
    }
    let tangents = read_glb_attribute(gltf, bin, &primitive["attributes"]["TANGENT"]);
    for tri in indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| tangents[i as usize * 4 + 3]);
        assert!(matches!(a, -1.0 | 1.0));
        assert_eq!(a, b);
        assert_eq!(a, c);
    }
    indices
}

fn assert_no_thigh_release(glb: &[u8]) {
    let (gltf, _) = read_glb_json(glb);
    let mesh = &gltf["meshes"][0];
    assert!(mesh["primitives"][0]["targets"].is_null());
    assert!(mesh["weights"].is_null());
    assert!(mesh["extras"]["targetNames"].is_null());
}
