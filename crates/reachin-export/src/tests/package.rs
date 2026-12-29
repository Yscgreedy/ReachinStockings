use super::*;

#[test]
fn fit_basis_exports_the_neutral_payload_without_changing_design_recipe() {
    let root = std::env::temp_dir().join(format!("reachin_target_neutral_{}", std::process::id()));
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        let dir = root.join(mannequin.cli_name());
        let mut design = find_preset("sheer_20d_black").unwrap();
        design.pose.mannequin = mannequin;
        design.silhouette.thigh_squish = 0.38;
        design.export.macro_resolution = 256;
        design.export.micro_resolution = 64;
        let preview = dir.join("preview");
        export_package(&design, &preview).unwrap();

        let mut manual_zero = design.clone();
        manual_zero.silhouette.thigh_squish = 0.0;
        let zero = dir.join("zero");
        export_package(&manual_zero, &zero).unwrap();

        design.export.fit_basis = ExportFitBasis::TargetNeutral;
        let out = dir.join("target");
        let report = export_package(&design, &out).unwrap();
        let saved = Recipe::from_json(&fs::read_to_string(out.join("recipe.rsk.json")).unwrap()).unwrap();
        assert_eq!(saved, design);
        let replay = dir.join("replay");
        export_package(&saved, &replay).unwrap();
        for p in &report.files {
            let relative = p.strip_prefix(&out).unwrap();
            let target_bytes = fs::read(p).unwrap();
            assert_eq!(target_bytes, fs::read(replay.join(relative)).unwrap(), "{relative:?}");
            if relative != Path::new("manifest.json") && relative != Path::new("recipe.rsk.json") {
                assert_eq!(target_bytes, fs::read(zero.join(relative)).unwrap(), "{relative:?}");
            }
        }
        assert_ne!(
            fs::read(out.join("stocking_lod0.glb")).unwrap(),
            fs::read(preview.join("stocking_lod0.glb")).unwrap(),
        );
        assert_no_thigh_release(&fs::read(out.join("stocking_lod0.glb")).unwrap());
        let manifest: serde_json::Value = serde_json::from_slice(
            &fs::read(out.join("manifest.json")).unwrap(),
        ).unwrap();
        assert_eq!(manifest["garment_fit"]["basis"], "target_neutral");
        assert_eq!(manifest["garment_fit"]["design_thigh_squish"], serde_json::json!(0.38f32));
        assert_eq!(manifest["garment_fit"]["generation_thigh_squish"], 0.0);
        let old_manifest: serde_json::Value = serde_json::from_slice(
            &fs::read(preview.join("manifest.json")).unwrap(),
        ).unwrap();
        assert!(old_manifest.get("garment_fit").is_none());
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn closed_external_cap_omits_only_undefined_uv_tangents_without_changing_geometry() {
    use std::fmt::Write;
    let root =
        std::env::temp_dir().join(format!("reachin_external_cap_uv_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let source = root.join("closed_tubes.obj");
    let (rings, sides) = (41, 24);
    let mut obj = String::new();
    // Two closed, outward-wound tapered tubes; the imported cylindrical UV
    // collapses each bottom cap to one V row, but its geometric faces are valid.
    for (leg, x) in [-0.12_f64, 0.12].into_iter().enumerate() {
        let start = leg * (rings * sides + 2) + 1;
        for m in 0..rings {
            let t = m as f64 / (rings - 1) as f64;
            let radius = 0.055 + 0.012 * t;
            for k in 0..sides {
                let theta = k as f64 * std::f64::consts::TAU / sides as f64;
                writeln!(
                    obj,
                    "v {:.9} {:.9} {:.9}",
                    x + radius * theta.cos(),
                    1.02 * t,
                    radius * theta.sin()
                )
                .unwrap();
            }
        }
        let bottom = start + rings * sides;
        let top = bottom + 1;
        writeln!(obj, "v {x:.9} 0 0\nv {x:.9} 1.02 0").unwrap();
        for m in 0..rings - 1 {
            for k in 0..sides {
                let a = start + m * sides + k;
                let b = start + m * sides + (k + 1) % sides;
                writeln!(
                    obj,
                    "f {a} {} {b}\nf {a} {} {}",
                    b + sides,
                    a + sides,
                    b + sides
                )
                .unwrap();
            }
        }
        for k in 0..sides {
            let a = start + k;
            let b = start + (k + 1) % sides;
            writeln!(
                obj,
                "f {bottom} {a} {b}\nf {top} {} {}",
                b + (rings - 1) * sides,
                a + (rings - 1) * sides
            )
            .unwrap();
        }
    }
    fs::write(&source, obj).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.body_mesh_path = Some(source.to_string_lossy().into_owned());
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
    let mut neutral = recipe.clone();
    neutral.silhouette.thigh_squish = 0.0;
    let assets = generate_stocking_assets_for_body(&neutral, body.as_ref());
    let closed = root.join("closed");
    let report = export_package(&recipe, &closed).unwrap();
    assert_eq!(report.tangent_warnings.len(), 3);
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(closed.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["glb_tangent_space"]["version"], 1);
    assert!(manifest["thigh_release"].is_null());
    for (lod, mesh) in [&assets.lod0, &assets.lod1, &assets.lod2]
        .into_iter()
        .enumerate()
    {
        let diagnostic = &manifest["glb_tangent_space"]["lods"][lod];
        assert_eq!(diagnostic["status"], "omitted_degenerate_uv");
        assert_eq!(diagnostic["reason"], "mikktspace_missing_basis");
        assert_eq!(diagnostic["uv_degenerate_triangles"], 2 * sides);
        assert!(diagnostic["missing_basis_corners"].as_u64().unwrap() > 0);
        assert!(glb::PreparedGlb::new(mesh, None, false).is_err());
        assert!(glb::PreparedGlb::new(mesh, Some(mesh), true).is_err());

        let bytes = fs::read(closed.join(format!("stocking_lod{lod}.glb"))).unwrap();
        let (gltf, bin) = read_glb_json(&bytes);
        let primitive = &gltf["meshes"][0]["primitives"][0];
        assert!(primitive["attributes"]["TANGENT"].is_null());
        assert!(gltf["materials"][0]["normalTexture"].is_object());
        assert_eq!(
            glb_accessor_bytes(&gltf, bin, &primitive["indices"]),
            bytemuck::cast_slice::<_, u8>(&mesh.indices)
        );
        let positions: Vec<_> = mesh.vertices.iter().map(|v| v.position).collect();
        let normals: Vec<_> = mesh.vertices.iter().map(|v| v.normal).collect();
        let uvs: Vec<_> = mesh
            .vertices
            .iter()
            .map(|v| [v.uv[0], 1.0 - v.uv[1]])
            .collect();
        let joints: Vec<_> = mesh.vertices.iter().map(|v| v.joints).collect();
        let weights: Vec<_> = mesh.vertices.iter().map(|v| v.weights).collect();
        for (attr, expected) in [
            ("POSITION", bytemuck::cast_slice::<_, u8>(&positions)),
            ("NORMAL", bytemuck::cast_slice::<_, u8>(&normals)),
            ("TEXCOORD_0", bytemuck::cast_slice::<_, u8>(&uvs)),
            ("JOINTS_0", bytemuck::cast_slice::<_, u8>(&joints)),
            ("WEIGHTS_0", bytemuck::cast_slice::<_, u8>(&weights)),
        ] {
            assert_eq!(
                glb_accessor_bytes(&gltf, bin, &primitive["attributes"][attr]),
                expected
            );
        }
    }

    recipe.silhouette.open_toe = true;
    let open = root.join("open");
    let report = export_package(&recipe, &open).unwrap();
    assert!(report.tangent_warnings.is_empty());
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(open.join("manifest.json")).unwrap()).unwrap();
    assert!(manifest.get("glb_tangent_space").is_none());
    let bytes = fs::read(open.join("stocking_lod0.glb")).unwrap();
    let (gltf, _) = read_glb_json(&bytes);
    assert!(gltf["meshes"][0]["primitives"][0]["attributes"]["TANGENT"].is_number());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn public_checked_glb_refuses_undefined_tangent_and_legacy_omits_it() {
    use bytemuck::Zeroable;
    let mesh = reachin_geometry::GeneratedMesh {
        name: "singular_tangent_frame".into(),
        vertices: [
            ([0., 0., 0.], [0., 0.]),
            ([1., 0., 0.], [1., 0.]),
            ([0., 1., 0.], [0., 1.]),
        ]
        .map(|(position, uv)| GarmentVertex {
            position,
            uv,
            normal: [1., 0., 0.],
            tangent: [0., 0., 1., 1.],
            weights: [1., 0., 0., 0.],
            ..GarmentVertex::zeroed()
        })
        .to_vec(),
        indices: vec![0, 1, 2],
        quads: vec![],
        squish_morph_deltas: vec![[0., 0., 0.1]; 3],
    };
    let recipe = find_preset("sheer_20d_black").unwrap();
    let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let pbr = OpenPbrSurface::from_recipe(&recipe);
    let png = encode_png(&BakedImage {
        width: 1,
        height: 1,
        pixels: vec![128, 128, 255, 255],
    })
    .unwrap();
    assert!(glb::try_build_glb(&mesh, body.skeleton(), &pbr, true, &png, &png, &png).is_err());
    let bytes = glb::build_glb(&mesh, body.skeleton(), &pbr, true, &png, &png, &png);
    let (gltf, bin) = read_glb_json(&bytes);
    let primitive = &gltf["meshes"][0]["primitives"][0];
    assert!(primitive["attributes"]["TANGENT"].is_null());
    assert!(primitive["targets"][0]["TANGENT"].is_null());
    assert_eq!(
        read_glb_attribute(&gltf, bin, &primitive["attributes"]["POSITION"]),
        mesh.vertices
            .iter()
            .flat_map(|v| v.position)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        read_glb_attribute(&gltf, bin, &primitive["attributes"]["NORMAL"]),
        mesh.vertices
            .iter()
            .flat_map(|v| v.normal)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        read_glb_attribute(&gltf, bin, &primitive["targets"][0]["POSITION"]),
        [0., 0., -0.1].repeat(3)
    );
}

#[test]
fn procedural_thigh_release_reaches_zero_strength_on_each_exported_lod() {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.use_cc0_mannequin = false;
    recipe.silhouette.thigh_squish = 1.0;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let dir =
        std::env::temp_dir().join(format!("reachin_thigh_release_{}", std::process::id()));
    export_package(&recipe, &dir).unwrap();

    let basis = generate_stocking_assets(&recipe);
    let mut zero_strength = recipe.clone();
    zero_strength.silhouette.thigh_squish = 0.0;
    let released = generate_stocking_assets(&zero_strength);
    for (lod, (basis, released)) in [&basis.lod0, &basis.lod1, &basis.lod2]
        .into_iter()
        .zip([&released.lod0, &released.lod1, &released.lod2])
        .enumerate()
    {
        let glb = fs::read(dir.join(format!("stocking_lod{lod}.glb"))).unwrap();
        let (gltf, bin) = read_glb_json(&glb);
        let mesh = &gltf["meshes"][0];
        let primitive = &mesh["primitives"][0];
        assert_eq!(mesh["weights"], serde_json::json!([0.0]));
        assert_eq!(
            mesh["extras"]["targetNames"],
            serde_json::json!([glb::THIGH_RELEASE_TARGET])
        );

        let indices = assert_oriented_glb_corners(&gltf, bin, basis);
        let released_tangents = tangent_domains::corner_tangents(released).unwrap();
        let count = gltf["accessors"]
            [primitive["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"]
            .as_u64()
            .unwrap() as usize;
        for (name, stride) in [("POSITION", 3), ("NORMAL", 3), ("TANGENT", 4)] {
            let start = read_glb_attribute(&gltf, bin, &primitive["attributes"][name]);
            let delta = read_glb_attribute(&gltf, bin, &primitive["targets"][0][name]);
            assert_eq!(start.len(), stride * count);
            assert_eq!(delta.len(), 3 * count);
            assert!(
                delta.iter().any(|d| d.abs() > 1e-5),
                "{name} must respond to release"
            );
            for (corner, (&src, &dst)) in released.indices.iter().zip(&indices).enumerate() {
                let end_vertex = &released.vertices[src as usize];
                let end = match name {
                    "POSITION" => [
                        end_vertex.position[0],
                        end_vertex.position[1],
                        end_vertex.position[2],
                        0.0,
                    ],
                    "NORMAL" => [
                        end_vertex.normal[0],
                        end_vertex.normal[1],
                        end_vertex.normal[2],
                        0.0,
                    ],
                    _ => released_tangents[corner],
                };
                let dst = dst as usize;
                for j in 0..3 {
                    assert!(
                        (start[dst * stride + j] + delta[dst * 3 + j] - end[j]).abs() <= 5e-7
                    );
                }
                if stride == 4 {
                    assert_eq!(start[dst * stride + 3], end[3]);
                }
            }
        }
    }

    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["thigh_release"]["files"],
        serde_json::json!([
            "stocking_lod0.glb",
            "stocking_lod1.glb",
            "stocking_lod2.glb"
        ])
    );

    for (name, mut control) in [("zero", zero_strength), ("disabled", recipe)] {
        control.export.export_lods = false;
        if name == "disabled" {
            control.export.export_body_squish_morph = false;
        }
        let out = dir.join(name);
        export_package(&control, &out).unwrap();
        assert_no_thigh_release(&fs::read(out.join("stocking_lod0.glb")).unwrap());
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap();
        assert!(manifest["thigh_release"].is_null());
    }
    let _ = fs::remove_dir_all(&dir);
}

fn assert_obj_faces(out_dir: &Path, mesh: &reachin_geometry::GeneratedMesh) -> (usize, usize) {
    let obj = fs::read_to_string(out_dir.join("stocking_subd.obj")).unwrap();
    let mut quads = 0;
    let mut triangles = 0;
    let mut triangulated = Vec::new();
    for line in obj.lines().filter_map(|line| line.strip_prefix("f ")) {
        let face: Vec<_> = line
            .split_whitespace()
            .map(|corner| {
                let mut indexes = corner.split('/').map(|part| part.parse::<u32>().unwrap());
                let position = indexes.next().unwrap();
                assert_eq!(indexes.next(), Some(position));
                assert_eq!(indexes.next(), Some(position));
                assert_eq!(indexes.next(), None);
                assert!(position > 0 && position as usize <= mesh.vertex_count());
                position - 1
            })
            .collect();
        match *face.as_slice() {
            [a, b, c] => {
                triangulated.push([a, b, c]);
                triangles += 1;
            }
            [a, b, c, d] => {
                triangulated.extend([[a, b, c], [a, c, d]]);
                quads += 1;
            }
            _ => panic!("unexpected OBJ face: {line}"),
        }
    }
    let mut expected = mesh.indices.as_chunks::<3>().0.to_vec();
    triangulated.sort_unstable();
    expected.sort_unstable();
    assert_eq!(triangulated, expected, "OBJ must preserve the rendered topology");
    (quads, triangles)
}

#[test]
fn export_package_writes_valid_glb_obj_mtlx_and_pngs() {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;

    let dir = std::env::temp_dir().join("reachin_export_unit_test");
    let _ = fs::remove_dir_all(&dir);
    let report = export_package(&recipe, &dir).expect("export must succeed");

    assert!(report.files.len() >= 15);
    // --- Strict glTF 2.0 / GLB Structural Validation ---
    let glb_bytes = fs::read(dir.join("stocking_lod0.glb")).unwrap();
    assert_eq!(&glb_bytes[0..4], b"glTF");
    let version = u32::from_le_bytes(glb_bytes[4..8].try_into().unwrap());
    assert_eq!(version, 2);
    let declared_len = u32::from_le_bytes(glb_bytes[8..12].try_into().unwrap()) as usize;
    assert_eq!(declared_len, glb_bytes.len());

    // Chunk 0: JSON
    let json_len = u32::from_le_bytes(glb_bytes[12..16].try_into().unwrap()) as usize;
    let json_type = u32::from_le_bytes(glb_bytes[16..20].try_into().unwrap());
    assert_eq!(json_type, 0x4E4F_534A, "chunk 0 must be JSON");
    assert_eq!(json_len % 4, 0, "JSON chunk length must be 4-byte aligned");
    let json_start = 20;
    let json_end = json_start + json_len;
    let gltf: serde_json::Value =
        serde_json::from_slice(&glb_bytes[json_start..json_end]).expect("valid glTF JSON");

    // Chunk 1: BIN
    let bin_len =
        u32::from_le_bytes(glb_bytes[json_end..json_end + 4].try_into().unwrap()) as usize;
    let bin_type =
        u32::from_le_bytes(glb_bytes[json_end + 4..json_end + 8].try_into().unwrap());
    assert_eq!(bin_type, 0x004E_4942, "chunk 1 must be BIN\\0");
    assert_eq!(bin_len % 4, 0, "BIN chunk length must be 4-byte aligned");
    assert_eq!(json_end + 8 + bin_len, glb_bytes.len());

    let buf_byte_len = gltf["buffers"][0]["byteLength"].as_u64().unwrap() as usize;
    assert_eq!(buf_byte_len, bin_len);

    // BufferView bounds validation.
    let buffer_views = gltf["bufferViews"].as_array().unwrap();
    for (i, bv) in buffer_views.iter().enumerate() {
        let offset = bv["byteOffset"].as_u64().unwrap() as usize;
        let length = bv["byteLength"].as_u64().unwrap() as usize;
        assert!(
            offset + length <= bin_len,
            "bufferView[{i}] out of bounds: {offset}+{length} > {bin_len}"
        );
    }

    // Accessor bounds & counts validation.
    let accessors = gltf["accessors"].as_array().unwrap();
    for (i, acc) in accessors.iter().enumerate() {
        let bv_idx = acc["bufferView"].as_u64().unwrap() as usize;
        let bv = &buffer_views[bv_idx];
        let bv_len = bv["byteLength"].as_u64().unwrap() as usize;
        let count = acc["count"].as_u64().unwrap() as usize;
        let elem_sz = accessor_element_size(
            acc["componentType"].as_u64().unwrap(),
            acc["type"].as_str().unwrap(),
        );
        assert!(
            count * elem_sz <= bv_len,
            "accessor[{i}] exceeds bufferView[{bv_idx}]: {} > {bv_len}",
            count * elem_sz
        );
    }

    let prim = &gltf["meshes"][0]["primitives"][0];
    let pos_count = accessors[prim["attributes"]["POSITION"].as_u64().unwrap() as usize]
        ["count"]
        .as_u64()
        .unwrap();
    for attr in ["NORMAL", "TANGENT", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"] {
        let acc_idx = prim["attributes"][attr].as_u64().unwrap() as usize;
        assert_eq!(
            accessors[acc_idx]["count"].as_u64().unwrap(),
            pos_count,
            "{attr} count must match POSITION"
        );
    }

    assert_eq!(
        gltf["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"],
        1.0
    );
    let mesh = generate_stocking_assets(&recipe).lod0;
    assert_oriented_glb_corners(&gltf, &glb_bytes[json_end + 8..], &mesh);

    // Skin joint count matches inverseBindMatrices accessor count.
    let skin = &gltf["skins"][0];
    let skin_joints = skin["joints"].as_array().unwrap().len();
    let ibm_acc = skin["inverseBindMatrices"].as_u64().unwrap() as usize;
    assert_eq!(
        accessors[ibm_acc]["count"].as_u64().unwrap() as usize,
        skin_joints
    );
    assert!(skin_joints >= 6);

    // Morph target presence.
    let targets = prim["targets"].as_array().expect("morph targets must exist");
    assert!(!targets.is_empty());
    let morph_acc = targets[0]["POSITION"].as_u64().unwrap() as usize;
    assert_eq!(accessors[morph_acc]["count"].as_u64().unwrap(), pos_count);
    let target_names = gltf["meshes"][0]["extras"]["targetNames"]
        .as_array()
        .unwrap();
    assert_eq!(target_names[0].as_str().unwrap(), glb::THIGH_RELEASE_TARGET);

    // --- 16-bit Displacement PNG Header Verification ---
    let disp_bytes = fs::read(dir.join("textures/Displacement16.png")).unwrap();
    let decoder = png::Decoder::new(disp_bytes.as_slice());
    let reader = decoder.read_info().expect("valid 16-bit PNG");
    let info = reader.info();
    assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
    assert_eq!(info.color_type, png::ColorType::Grayscale);
    assert_eq!(info.width, 256);
    assert_eq!(info.height, 256);

    // --- BodyOcclusionMask, MaterialX 1.39 OpenPBR, openpbr_material.json, Shaders, OBJ ---
    assert!(fs::metadata(dir.join("textures/BodyOcclusionMask.png")).unwrap().len() > 0);
    let expected_pbr = OpenPbrSurface::from_recipe(&recipe);

    // openpbr_material.json round-trip
    let openpbr_text = fs::read_to_string(dir.join("openpbr_material.json")).unwrap();
    let parsed_pbr: OpenPbrSurface =
        serde_json::from_str(&openpbr_text).expect("valid openpbr_material.json");
    assert_eq!(parsed_pbr, expected_pbr);

    // GLB extensionsUsed & material OpenPBR KHR extensions
    let ext_used = gltf["extensionsUsed"]
        .as_array()
        .expect("extensionsUsed must exist");
    for ext in [
        "KHR_materials_sheen",
        "KHR_materials_clearcoat",
        "KHR_materials_anisotropy",
    ] {
        assert!(
            ext_used.iter().any(|v| v.as_str() == Some(ext)),
            "GLB extensionsUsed missing {ext}"
        );
    }
    let mat_ext = &gltf["materials"][0]["extensions"];
    assert!(
        (mat_ext["KHR_materials_sheen"]["sheenRoughnessFactor"]
            .as_f64()
            .unwrap() as f32
            - expected_pbr.fuzz_roughness)
            .abs()
            < 1e-5
    );
    let sheen_color = mat_ext["KHR_materials_sheen"]["sheenColorFactor"]
        .as_array()
        .unwrap();
    assert_eq!(sheen_color.len(), 3);
    assert!(
        (mat_ext["KHR_materials_clearcoat"]["clearcoatFactor"]
            .as_f64()
            .unwrap() as f32
            - expected_pbr.coat_weight)
            .abs()
            < 1e-5
    );
    assert!(
        (mat_ext["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"]
            .as_f64()
            .unwrap() as f32
            - expected_pbr.coat_roughness)
            .abs()
            < 1e-5
    );
    assert!(
        (mat_ext["KHR_materials_anisotropy"]["anisotropyStrength"]
            .as_f64()
            .unwrap() as f32
            - expected_pbr.specular_roughness_anisotropy)
            .abs()
            < 1e-5
    );
    assert!(
        mat_ext["KHR_materials_anisotropy"]["anisotropyRotation"]
            .as_f64()
            .is_some()
    );

    // MaterialX 1.39 open_pbr_surface
    let mtlx = fs::read_to_string(dir.join("stocking.mtlx")).unwrap();
    assert!(mtlx.contains("version=\"1.39\""));
    assert!(mtlx.contains("<open_pbr_surface name=\"SR_Stocking_OpenPBR\" type=\"surfaceshader\">"));
    for param in [
        "base_weight",
        "base_color",
        "base_diffuse_roughness",
        "specular_weight",
        "specular_roughness",
        "specular_roughness_anisotropy",
        "specular_ior",
        "coat_weight",
        "coat_roughness",
        "coat_darkening",
        "fuzz_weight",
        "fuzz_color",
        "fuzz_roughness",
        "geometry_thin_walled",
        "geometry_opacity",
        "geometry_normal",
        "<displacement",
    ] {
        assert!(mtlx.contains(param), "stocking.mtlx missing {param}");
    }
    for tex in [
        "BaseColor.png",
        "Normal.png",
        "ORM.png",
        "DenierStretchAlpha.png",
        "Displacement16.png",
    ] {
        assert!(mtlx.contains(tex), "stocking.mtlx missing {tex}");
    }
    assert!(fs::read_to_string(dir.join("Unity_Stocking.hlsl")).unwrap().contains("ReachinEvalOpacity"));
    assert!(fs::read_to_string(dir.join("Godot4_Stocking.gdshader")).unwrap().contains("shader_type spatial"));
    assert!(fs::read_to_string(dir.join("import_blender.py")).unwrap().contains("openpbr_material.json"));

    let (obj_quads, obj_triangles) = assert_obj_faces(&dir, &mesh);
    assert_eq!(obj_quads, mesh.quad_count());
    assert!(obj_triangles > 0, "exported triangles must be present");

    // --- Engineering manifest.json ---
    let manifest_text = fs::read_to_string(dir.join("manifest.json")).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest_text).expect("valid manifest.json");
    assert_eq!(manifest["schema_version"].as_str().unwrap(), recipe.schema_version);
    assert_eq!(manifest["body_mesh_source"], "builtin_cc0_female_lower");
    assert_eq!(
        manifest["material_standard"].as_str().unwrap(),
        "OpenPBR 1.0 (MaterialX 1.39)"
    );
    assert_eq!(
        manifest["obj_topology"],
        serde_json::json!({"quads": obj_quads, "triangles": obj_triangles})
    );
    assert_eq!(manifest["macro_resolution"].as_u64().unwrap(), 256);
    assert_eq!(manifest["micro_resolution"].as_u64().unwrap(), 64);
    assert_eq!(manifest["skeleton_joint_count"].as_u64().unwrap() as usize, skin_joints);
    assert_eq!(
        manifest["lod_budgets"]["lod0_tris"].as_u64().unwrap() as usize,
        report.lod0_tris
    );
    assert!(
        manifest["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("textures/Displacement16.png"))
    );
    assert!(
        manifest["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("openpbr_material.json"))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn default_export_uses_the_bundled_rest_mesh_and_skeleton() {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.pose.preset = reachin_core::PosePreset::Squat;

    let dir = std::env::temp_dir().join(format!("reachin_export_cc0_{}", std::process::id()));
    let report = export_package(&recipe, &dir).expect("bundled export");
    let profile = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let mesh = generate_stocking_assets_for_body(&recipe, profile.as_ref()).lod0;
    assert_eq!(assert_obj_faces(&dir, &mesh), (0, report.lod0_tris));
    assert!(report.lod0_tris > 0);

    let glb = fs::read(dir.join("stocking_lod0.glb")).unwrap();
    let (gltf, bin) = read_glb_json(&glb);
    let primitive = &gltf["meshes"][0]["primitives"][0];
    let exported_count = gltf["accessors"]
        [primitive["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"]
        .as_u64()
        .unwrap() as usize;
    assert!(
        exported_count > mesh.vertex_count(),
        "CC0 has shared vertices across tangent domains"
    );
    assert_oriented_glb_corners(&gltf, bin, &mesh);
    let inverse_bind = profile
        .skeleton()
        .joints
        .iter()
        .map(|j| j.inverse_bind_matrix.to_cols_array_2d())
        .collect::<Vec<_>>();
    assert_eq!(
        glb_accessor_bytes(&gltf, bin, &gltf["skins"][0]["inverseBindMatrices"]),
        bytemuck::cast_slice::<_, u8>(&inverse_bind)
    );

    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(dir.join("manifest.json")).unwrap()
    ).unwrap();
    assert_eq!(manifest["body_mesh_source"], "builtin_cc0_female_lower");
    assert_eq!(manifest["skeleton_source"], "reachin_estimated_from_geometry");
    assert_eq!(
        manifest["thigh_release"]["target_name"],
        serde_json::json!(glb::THIGH_RELEASE_TARGET)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn strict_style_topology_rejects_before_writes_and_preserves_warn_mode_payloads() {
    let root = std::env::temp_dir()
        .join(format!("reachin_style_topology_{}", std::process::id()));
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.silhouette.s_end = 0.78;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let warn = root.join("warn");
    let report = export_package(&recipe, &warn).unwrap();
    assert_eq!(report.topology_warnings.len(), 3);
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(warn.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["style_topology"]["matches_style"], false);
    let hi = manifest["style_topology"]["coverage_bounds"][1].as_f64().unwrap();
    assert!((hi - 0.78).abs() < 1e-6);
    assert_eq!(manifest["style_topology"]["lods"][0]["actual_pieces"], 1);
    let recipe_json = serde_json::to_value(&recipe).unwrap();
    assert!(recipe_json["export"].get("require_style_topology").is_none());

    recipe.export.require_style_topology = true;
    let rejected = root.join("rejected");
    let err = export_package(&recipe, &rejected).unwrap_err();
    assert!(err.contains("Style topology mismatch"));
    assert!(!rejected.exists());
    // Rejection must also leave a preexisting output directory untouched.
    let sentinel = root.join("existing");
    fs::create_dir(&sentinel).unwrap();
    fs::write(sentinel.join("keep"), b"unchanged").unwrap();
    assert!(export_package(&recipe, &sentinel).is_err());
    assert_eq!(fs::read(sentinel.join("keep")).unwrap(), b"unchanged");
    assert_eq!(fs::read_dir(&sentinel).unwrap().count(), 1);

    recipe.silhouette.s_end = 0.62;
    let compatible = root.join("compatible");
    let report = export_package(&recipe, &compatible).unwrap();
    assert!(report.topology_warnings.is_empty());
    let mut permissive = recipe.clone();
    permissive.export.require_style_topology = false;
    let permissive_out = root.join("permissive");
    let report = export_package(&permissive, &permissive_out).unwrap();
    assert!(report.topology_warnings.is_empty());
    for file in fs::read_dir(&compatible).unwrap().filter_map(Result::ok) {
        let path = file.path();
        let name = file.file_name();
        if path.is_file() && name != "recipe.rsk.json" && name != "manifest.json" {
            assert_eq!(fs::read(&path).unwrap(), fs::read(permissive_out.join(name)).unwrap());
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn export_rejects_a_cut_between_disconnected_body_surfaces_without_writes() {
    let root = std::env::temp_dir()
        .join(format!("reachin_export_empty_cut_{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let body = root.join("disconnected.obj");
    fs::write(
        &body,
        "v 0 0 0\nv 0.1 0 0\nv 0 0 0.1\nv 0 1 0\nv 0.1 1 0\nv 0 1 0.1\nf 1 2 3\nf 4 5 6\n",
    )
    .unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.body_mesh_path = Some(body.to_string_lossy().into_owned());
    recipe.silhouette.s_start = 0.1;
    recipe.silhouette.s_end = 0.8;
    let out = root.join("out");
    let result = export_package(&recipe, &out);
    let wrote_output = out.exists();
    fs::remove_dir_all(&root).unwrap();
    assert!(result.unwrap_err().contains("No garment triangles"));
    assert!(!wrote_output);
}

#[test]
fn export_package_supports_external_body_obj() {
    let dir = std::env::temp_dir().join("reachin_export_ext_body_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // Build a minimal valid dual-leg synthetic OBJ mesh.
    let mut obj = String::new();
    let mut v_idx = 1usize;
    for leg_x in [-0.095f32, 0.095f32] {
        let start = v_idx;
        let rings = 8usize;
        let segs = 12usize;
        for r in 0..=rings {
            let t = r as f32 / rings as f32;
            let y = t * 1.02;
            let rad = 0.045 + 0.03 * t;
            for s in 0..segs {
                let ang = s as f32 / segs as f32 * std::f32::consts::TAU;
                let x = leg_x + rad * ang.cos();
                let z = rad * ang.sin();
                obj.push_str(&format!("v {x:.5} {y:.5} {z:.5}\n"));
                v_idx += 1;
            }
        }
        for r in 0..rings {
            for s in 0..segs {
                let s1 = (s + 1) % segs;
                let a = start + r * segs + s;
                let b = start + r * segs + s1;
                let c = start + (r + 1) * segs + s1;
                let d = start + (r + 1) * segs + s;
                obj.push_str(&format!("f {a} {b} {c}\n"));
                obj.push_str(&format!("f {a} {c} {d}\n"));
            }
        }
    }
    let body_obj = dir.join("synthetic_body.obj");
    fs::write(&body_obj, obj).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.body_mesh_path = Some(body_obj.to_string_lossy().into_owned());

    let out_dir = dir.join("out");
    let report = export_package(&recipe, &out_dir).expect("external body export must succeed");
    assert!(report.lod0_tris > 0);
    let imported = ImportedBodyMesh::from_file(&body_obj).unwrap();
    let mesh = generate_stocking_assets_for_body(&recipe, &imported).lod0;
    assert_eq!(assert_obj_faces(&out_dir, &mesh), (0, report.lod0_tris));

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["body_mesh_source"], "external");
    assert_eq!(manifest["body_alignment"]["version"], 1);
    assert_eq!(manifest["body_alignment"]["source_position_space"], "obj_file_coordinates");
    assert_eq!(manifest["body_alignment"]["scene_placement"]["status"], "not_applicable");
    assert_eq!(manifest["body_alignment"]["matrix_layout"], "column_major");
    assert!(!manifest.to_string().contains("synthetic_body.obj"));

    assert_eq!(manifest["skeleton_source"], "reachin_estimated_from_geometry");
    assert!(manifest["thigh_release"].is_null());
    assert_no_thigh_release(&fs::read(out_dir.join("stocking_lod0.glb")).unwrap());
    let package_json = fs::read_to_string(out_dir.join("recipe.rsk.json")).unwrap();
    let packaged = Recipe::from_json(&package_json).unwrap();
    assert!(packaged.body_mesh_path.is_none());
    assert!(packaged.body_mesh_required);
    let replay_without_external = dir.join("replay_without_external");
    assert!(
        export_package(&packaged, &replay_without_external)
            .unwrap_err()
            .contains("--body")
    );
    assert!(!replay_without_external.exists());
    assert!(manifest["skeleton_joint_count"].as_u64().unwrap() >= 6);
    assert_eq!(
        manifest["obj_topology"],
        serde_json::json!({"quads": 0, "triangles": report.lod0_tris})
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn export_package_with_accessories_emits_modular_glb_obj_openpbr_and_mtlx() {
    use reachin_core::find_accessory_kit;

    let dir = std::env::temp_dir().join(format!(
        "reachin_export_acc_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let mut garter = find_accessory_kit("french_garter").unwrap().accessories;
    let harness = find_accessory_kit("tech_harness_chain").unwrap().accessories;
    garter.extend(harness);
    recipe.accessories = garter;
    let expected_count = recipe.accessories.len();

    let report = export_package(&recipe, &dir).expect("export with accessories must succeed");
    assert!(report.accessory_lod0_tris > 0);
    assert!(dir.join("stocking_lod0.glb").exists());
    assert!(dir.join("accessories_lod0.glb").exists());
    assert!(dir.join("accessories_subd.obj").exists());
    assert!(dir.join("accessories_openpbr.json").exists());

    let acc_glb = fs::read(dir.join("accessories_lod0.glb")).unwrap();
    assert_eq!(&acc_glb[0..4], b"glTF");
    let acc_pbr: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("accessories_openpbr.json")).unwrap())
            .unwrap();
    assert!(acc_pbr.as_array().unwrap().len() >= expected_count);

    let mtlx = fs::read_to_string(dir.join("stocking.mtlx")).unwrap();
    assert!(mtlx.contains("<open_pbr_surface name=\"SR_Acc_"));

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["accessories"]["count"], expected_count);
    assert_eq!(manifest["accessories"]["lod0_tris"], report.accessory_lod0_tris);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn export_static_contact_disabled_retains_null_manifest() {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
        "../../../../docs/tension-v1.json"
    )).unwrap();
    recipe.industrial.tension.as_mut().unwrap().contact = false;

    let dir = std::env::temp_dir().join(format!(
        "reachin_contact_disabled_report_{}", std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    export_package(&recipe, &dir).expect("contact-disabled package must still export");
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest.get("static_contact_lod0"), Some(&serde_json::Value::Null),
        "opt-out must retain the existing null field"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn export_package_with_accessories_and_static_contact() {
    use reachin_core::{find_accessory_kit, industrial::IndustrialSpec};

    let dir = std::env::temp_dir().join(format!(
        "reachin_export_acc_contact_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.industrial =
        IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    let mut garter = find_accessory_kit("french_garter").unwrap().accessories;
    garter.extend(find_accessory_kit("tech_harness_chain").unwrap().accessories);
    recipe.accessories = garter;
    let expected_count = recipe.accessories.len();

    let report =
        export_package(&recipe, &dir).expect("export with accessories and contact must succeed");
    assert!(report.accessory_lod0_tris > 0);
    assert!(dir.join("stocking_lod0.glb").exists());
    assert!(dir.join("accessories_lod0.glb").exists());
    assert!(dir.join("stocking.mtlx").exists());
    assert!(dir.join("recipe.rsk.json").exists());

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    assert!(manifest["static_contact_lod0"]["max_gap_m"].as_f64().unwrap() > 0.0);
    let contact = &manifest["static_contact_lod0"];
    use reachin_geometry::contact::{CONTACT_M, MAX_ITERATIONS, MAX_LIFT_M, TOLERANCE_M};
    // Existing fields, units, and denominator must still describe the
    // original (pre-weld) LOD0, not a physical skin gap or area percentage.
    let assets = reachin_geometry::generate_stocking_assets(&recipe);
    let old = assets.contact.as_ref().unwrap();
    let as_f32 = |name: &str| contact[name].as_f64().unwrap() as f32;
    assert_eq!(contact["reference"], "mesher offset envelope");
    assert_eq!(contact["vertices"].as_u64().unwrap(), old.gap.len() as u64);
    assert_eq!(contact["iterations"].as_u64().unwrap(), old.iterations as u64);
    assert_eq!(as_f32("last_step_m"), old.residual_m);
    assert_eq!(as_f32("max_gap_m"), old.gap.iter().copied().fold(0., f32::max));
    assert_eq!(as_f32("mean_gap_m"), old.gap.iter().sum::<f32>() / old.gap.len() as f32);
    assert_eq!(contact["contact_vertices"].as_u64().unwrap(),
        old.gap.iter().filter(|&&h| h <= CONTACT_M).count() as u64);
    assert_eq!(as_f32("contact_threshold_m"), CONTACT_M);
    assert_eq!(as_f32("max_lift_m"), MAX_LIFT_M);
    assert_eq!(as_f32("step_tolerance_m"), TOLERANCE_M);
    assert_eq!(contact["iteration_limit"].as_u64().unwrap(), MAX_ITERATIONS as u64);
    assert!(as_f32("last_step_m") < TOLERANCE_M);

    let ankle = &contact["ankle"];
    assert_eq!(ankle["s_range"], serde_json::json!([0.09, 0.33]));
    let n = ankle["vertices"].as_u64().unwrap();
    assert!(n > 0 && n <= old.gap.len() as u64);
    assert!(ankle["contact_vertices"].as_u64().unwrap() <= n);
    assert!(ankle["capped_vertices"].as_u64().unwrap() <= n);
    assert!(ankle["p50_gap_m"].as_f64().unwrap() <= ankle["p95_gap_m"].as_f64().unwrap());
    assert!(ankle["p95_gap_m"].as_f64().unwrap() <= ankle["max_gap_m"].as_f64().unwrap());
    assert!(ankle["max_gap_m"].as_f64().unwrap() <= contact["max_gap_m"].as_f64().unwrap());
    assert_eq!(manifest["accessories"]["count"], expected_count);
    assert!(manifest["strain"].is_object());
    assert!(manifest["scy"].is_object());

    let reloaded =
        Recipe::from_json(&fs::read_to_string(dir.join("recipe.rsk.json")).unwrap())
            .expect("recipe.rsk.json must reload cleanly");
    assert_eq!(reloaded.industrial, recipe.industrial);
    assert_eq!(reloaded.accessories.len(), expected_count);

    let _ = fs::remove_dir_all(&dir);
}
