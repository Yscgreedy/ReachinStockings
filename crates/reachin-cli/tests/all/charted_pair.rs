//! Independent readback of the production CLI's full Generic closed garment.
use reachin_core::{BuiltinMannequin, ExportFitBasis, Recipe};
use reachin_export::glb_material::{MaterialDelivery, read_glb_materials};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stem = format!(
            "reachin-charted-pair-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        Self::allocate(&std::env::temp_dir(), &stem, &NEXT).unwrap()
    }

    fn allocate(parent: &Path, stem: &str, next: &AtomicU64) -> io::Result<Self> {
        loop {
            let id = next.fetch_add(1, Ordering::Relaxed);
            let root = parent.join(format!("{stem}-{id}"));
            match fs::create_dir(&root) {
                Ok(()) => return Ok(Self(root)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scratch_allocations_are_exclusive_even_with_a_shared_clock_tick() {
    use std::{sync::Barrier, thread};

    const WORKERS: usize = 8;
    let tmp = Scratch::new();
    let next = AtomicU64::new(0);
    let stem = "identical-clock-tick";
    let existing_dir = tmp.path(&format!("{stem}-0"));
    let existing_file = tmp.path(&format!("{stem}-1"));
    fs::create_dir(&existing_dir).unwrap();
    fs::write(existing_dir.join("owner"), b"unrelated directory data").unwrap();
    fs::write(&existing_file, b"unrelated file data").unwrap();
    let ready = Barrier::new(WORKERS);

    let scratches = thread::scope(|scope| {
        (0..WORKERS)
            .map(|worker| {
                let (parent, next, ready) = (&tmp.0, &next, &ready);
                scope.spawn(move || {
                    ready.wait();
                    let scratch = Scratch::allocate(parent, stem, next).unwrap();
                    fs::write(scratch.path("owner"), [worker as u8]).unwrap();
                    scratch
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });

    let paths: BTreeSet<_> = scratches.iter().map(|scratch| scratch.0.clone()).collect();
    let expected: BTreeSet<_> = (2..2 + WORKERS)
        .map(|id| tmp.path(&format!("{stem}-{id}")))
        .collect();
    assert_eq!(paths, expected);
    assert_eq!(next.load(Ordering::Relaxed), (2 + WORKERS) as u64);
    for (worker, scratch) in scratches.iter().enumerate() {
        assert_eq!(fs::read(scratch.path("owner")).unwrap(), [worker as u8]);
    }
    drop(scratches);
    assert_eq!(
        fs::read(existing_dir.join("owner")).unwrap(),
        b"unrelated directory data"
    );
    assert_eq!(fs::read(&existing_file).unwrap(), b"unrelated file data");

    let rejected = AtomicU64::new(0);
    let Err(error) = Scratch::allocate(&existing_file, stem, &rejected) else {
        panic!("scratch allocation accepted a non-directory parent");
    };
    assert_ne!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(rejected.load(Ordering::Relaxed), 1);
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}
fn good(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn run(command: &str, source: &Path, out: &Path, extra: &[&str]) -> Output {
    cli()
        .args([command, "--recipe"])
        .arg(source)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .unwrap()
}
fn source_recipe() -> Recipe {
    let mut recipe = Recipe::from_json(include_str!(
        "../../../../validation/asset-v1/mist-tangent97.rsk.json"
    ))
    .unwrap();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleGeneric;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.export.export_lods = false;
    recipe.export.export_body_squish_morph = false;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe
}
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}
fn n(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}
fn u32_at(data: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) as usize
}

struct Glb {
    bytes: Vec<u8>,
    doc: Value,
    bin_start: usize,
}
impl Glb {
    fn read(root: &Path) -> Self {
        let bytes = fs::read(root.join("stocking_lod0.glb")).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(u32_at(&bytes, 8), bytes.len());
        let end = 20 + u32_at(&bytes, 12);
        let doc = serde_json::from_slice(&bytes[20..end]).unwrap();
        assert_eq!(u32_at(&bytes, end) + end + 8, bytes.len());
        Self {
            bytes,
            doc,
            bin_start: end + 8,
        }
    }
    fn view(&self, index: usize) -> &[u8] {
        let v = &self.doc["bufferViews"][index];
        let start = self.bin_start + n(&v["byteOffset"]);
        &self.bytes[start..start + n(&v["byteLength"])]
    }
    fn accessor(&self, value: &Value) -> &[u8] {
        let a = &self.doc["accessors"][n(value)];
        assert!(a.get("byteOffset").is_none());
        self.view(n(&a["bufferView"]))
    }
    fn primitives(&self) -> &[Value] {
        self.doc["meshes"][0]["primitives"].as_array().unwrap()
    }
    fn image(&self, texture: &Value) -> &[u8] {
        let image = n(&self.doc["textures"][n(texture)]["source"]);
        self.view(n(&self.doc["images"][image]["bufferView"]))
    }
    fn binding_image(&self, material: usize, binding: &str) -> &[u8] {
        self.image(
            &self.doc["materials"][material]["extras"]["reachin_stockings"]["texture_bindings"]
                [binding]["texture"],
        )
    }
}

#[test]
fn full_generic_pair_preserves_legacy_corner_domain_and_isolates_both_optical_controls() {
    let tmp = Scratch::new();
    let input = tmp.path("recipe.json");
    let original = source_recipe().to_json_pretty().unwrap();
    fs::write(&input, &original).unwrap();
    let old = tmp.path("legacy");
    let paths: Vec<_> = ["base", "left", "right"]
        .map(|v| tmp.path(v))
        .into_iter()
        .collect();
    good(run("export", &input, &old, &[]));
    for (path, args) in paths.iter().zip([
        vec![],
        vec!["--left-specular-roughness", "0.82"],
        vec!["--right-specular-roughness", "0.82"],
    ]) {
        good(run("export-charted-pair", &input, path, &args));
    }
    assert_eq!(fs::read_to_string(&input).unwrap(), original);
    let legacy = Glb::read(&old);
    let bundles: Vec<_> = paths.iter().map(|p| Glb::read(p)).collect();
    let fields = ["base_color", "normal", "orm", "micro_normal", "optics"];
    let legacy_primitive = &legacy.primitives()[0];
    let legacy_indices = legacy.accessor(&legacy_primitive["indices"]);
    let face_count = legacy_indices.len() / 12;
    assert_eq!(face_count, 7096);
    for (k, glb) in bundles.iter().enumerate() {
        let receipt: Value =
            serde_json::from_slice(&fs::read(paths[k].join("chart_delivery.json")).unwrap())
                .unwrap();
        assert_eq!(receipt["glb_sha256"], hash(&glb.bytes));
        assert_eq!(
            receipt["resolved_recipe_sha256"],
            hash(&fs::read(paths[k].join("recipe.rsk.json")).unwrap())
        );
        assert_eq!(receipt["triangles"], face_count);
        let mut embedded = receipt.clone();
        embedded.as_object_mut().unwrap().remove("glb_sha256");
        assert_eq!(
            glb.doc["meshes"][0]["extras"]["reachin_charted_pair_v1"],
            embedded
        );
        assert_eq!(glb.primitives().len(), 3);
        let mut faces = vec![false; face_count];
        let mut reconstructed = vec![0; legacy_indices.len()];
        let mut reconstructed_raw = vec![0; legacy_indices.len()];
        let mut render_to_raw = std::collections::BTreeMap::new();
        let mut used_textures = BTreeSet::new();
        let mut used_images = BTreeSet::new();
        for (i, primitive) in glb.primitives().iter().enumerate() {
            assert_eq!(primitive["material"], i);
            for attribute in [
                "POSITION",
                "NORMAL",
                "TANGENT",
                "TEXCOORD_0",
                "JOINTS_0",
                "WEIGHTS_0",
            ] {
                assert_eq!(
                    glb.accessor(&primitive["attributes"][attribute]),
                    legacy.accessor(&legacy_primitive["attributes"][attribute]),
                    "{attribute} {i}"
                );
            }
            let indices = glb.accessor(&primitive["indices"]);
            let domain = &receipt["domains"][i];
            let ordinals = domain["face_ordinals"].as_array().unwrap();
            assert_eq!(indices.len(), ordinals.len() * 12);
            assert_eq!(domain["render_indices_sha256"], hash(indices));
            let raw_corners = domain["raw_corner_vertex_ids"].as_array().unwrap();
            assert_eq!(raw_corners.len(), ordinals.len() * 3);
            assert_eq!(domain["sampled_metric"]["unique_inverse_certified"], false);
            let joints = glb.accessor(&primitive["attributes"]["JOINTS_0"]);
            let weights = glb.accessor(&primitive["attributes"]["WEIGHTS_0"]);
            for (local, ordinal) in ordinals.iter().enumerate() {
                let o = n(ordinal);
                assert!(!faces[o]);
                faces[o] = true;
                reconstructed[o * 12..o * 12 + 12]
                    .copy_from_slice(&indices[local * 12..local * 12 + 12]);
                // Independent owner oracle on actual exported vertices. Any
                // positive root/pelvis or mixed-side joint means Shared.
                let vertex_owner = |id: usize| {
                    let side_mask = (0..4)
                        .filter(|&j| {
                            f32::from_le_bytes(
                                weights[id * 16 + j * 4..id * 16 + j * 4 + 4]
                                    .try_into()
                                    .unwrap(),
                            ) > 0.
                        })
                        .fold(0, |mask, j| {
                            let joint = u16::from_le_bytes(
                                joints[id * 8 + j * 2..id * 8 + j * 2 + 2]
                                    .try_into()
                                    .unwrap(),
                            );
                            mask | match joint {
                                2..=7 => 1,
                                8..=13 => 2,
                                0..=1 => 4,
                                _ => panic!("unknown joint"),
                            }
                        });
                    match side_mask {
                        1 => 0,
                        2 => 1,
                        _ => 2,
                    }
                };
                let owners = [0, 4, 8].map(|c| vertex_owner(u32_at(indices, local * 12 + c)));
                let expected = if owners.iter().all(|&s| s == owners[0]) {
                    owners[0]
                } else {
                    2
                };
                assert_eq!(i, expected);
                for c in 0..3 {
                    let raw_id = n(&raw_corners[3 * local + c]);
                    assert!(raw_id < n(&receipt["raw_vertices"]));
                    let render_id = u32_at(indices, local * 12 + c * 4);
                    if let Some(prior) = render_to_raw.insert(render_id, raw_id) {
                        assert_eq!(
                            prior, raw_id,
                            "inconsistent corner transfer across primitive domains"
                        );
                    }
                    reconstructed_raw[o * 12 + c * 4..o * 12 + c * 4 + 4]
                        .copy_from_slice(&(raw_id as u32).to_le_bytes());
                }
            }
            let payload =
                &glb.doc["materials"][i]["extras"]["reachin_stockings"]["texture_bindings"];
            for name in fields {
                let texture = n(&payload[name]["texture"]);
                assert!(used_textures.insert(texture));
                assert!(used_images.insert(n(&glb.doc["textures"][texture]["source"])));
                let key = if name == "optics" { "optics_v1" } else { name };
                assert_eq!(
                    domain["embedded_png_sha256"][key],
                    hash(glb.binding_image(i, name))
                );
            }
        }
        assert_eq!(used_images.len(), 15);
        assert!(faces.iter().all(|&f| f));
        assert_eq!(reconstructed, legacy_indices);
        assert_eq!(hash(&reconstructed), receipt["render_index_sha256"]);
        assert_eq!(hash(&reconstructed_raw), receipt["raw_index_sha256"]);
        assert_eq!(render_to_raw.len(), n(&receipt["render_vertices"]));
        let m = read_glb_materials(&glb.bytes).unwrap();
        assert_eq!(m.len(), 3);
        assert!(
            m.iter()
                .all(|m| matches!(m, MaterialDelivery::Embedded(v) if v.optics.is_some()))
        );
    }
    let base = &bundles[0];
    // Actual Generic neutral left/right optics no longer use the same image.
    assert_ne!(
        base.binding_image(0, "optics"),
        base.binding_image(1, "optics")
    );
    assert_ne!(
        base.binding_image(0, "base_color"),
        base.binding_image(1, "base_color")
    );
    for (i, intervention) in bundles[1..].iter().enumerate() {
        for material in 0..3 {
            let baseline =
                &base.doc["materials"][material]["extras"]["reachin_stockings"]["openpbr_surface"];
            let actual = &intervention.doc["materials"][material]["extras"]["reachin_stockings"]["openpbr_surface"];
            let mut expected = baseline.clone();
            if material == i {
                expected["specular_roughness"] = actual["specular_roughness"].clone();
                assert!((actual["specular_roughness"].as_f64().unwrap() - 0.82).abs() < 1e-6);
            }
            assert_eq!(actual, &expected);
            for map in fields {
                let a = base.binding_image(material, map);
                let b = intervention.binding_image(material, map);
                if i == material && map == "orm" {
                    assert_ne!(a, b);
                    let decode = |raw| {
                        let mut reader = png::Decoder::new(Cursor::new(raw)).read_info().unwrap();
                        let mut pixels = vec![0; reader.output_buffer_size()];
                        let frame = reader.next_frame(&mut pixels).unwrap();
                        pixels.truncate(frame.buffer_size());
                        assert_eq!(frame.color_type, png::ColorType::Rgba);
                        pixels
                    };
                    let mut changed = 0;
                    for (a, b) in decode(a).as_chunks::<4>().0.iter().zip(decode(b).as_chunks::<4>().0) {
                        assert_eq!([a[0], a[2], a[3]], [b[0], b[2], b[3]]);
                        changed += usize::from(a[1] != b[1]);
                    }
                    assert!(changed > 10_000);
                } else {
                    assert_eq!(a, b, "material={material} map={map}");
                }
            }
        }
    }
}

#[test]
fn charted_pair_refuses_unsupported_scope_and_never_reuses_output_directory() {
    let tmp = Scratch::new();
    let input = tmp.path("recipe.json");
    let out = tmp.path("unused");
    let value = serde_json::to_value(source_recipe()).unwrap();
    fs::write(&input, serde_json::to_vec(&value).unwrap()).unwrap();
    for flags in [
        vec!["--left-specular-roughness", "NaN"],
        vec!["--left-specular-roughness", "\u{2212}1"],
        vec!["--right-specular-roughness", "1.1"],
        vec!["--right-specular-roughness", "auto"],
        vec![
            "--left-specular-roughness",
            "0.3",
            "--left-specular-roughness",
            "0.4",
        ],
        vec!["--body", "other.obj"],
        vec!["--left-specular-roughness"],
    ] {
        assert!(
            !run("export-charted-pair", &input, &out, &flags)
                .status
                .success()
        );
        assert!(!out.exists());
    }
    for (field, bad) in [
        ("/body_mesh_required", json!(true)),
        ("/pose/preset", json!("seated")),
        ("/pose/knee_bend", json!(0.2)),
        ("/export/export_lods", json!(true)),
        ("/export/export_body_squish_morph", json!(true)),
        ("/export/fit_basis", json!("preview_shape")),
        ("/export/optics_v1", json!(false)),
        ("/export/macro_resolution", json!(4096)),
        ("/silhouette/open_toe", json!(true)),
        ("/silhouette/cut_type", json!("thigh_high")),
        ("/silhouette/s_start", json!(0.1)),
        ("/textile/weave_type", json!("fishnet")),
        ("/silhouette/back_seam", json!(true)),
    ] {
        let mut recipe = value.clone();
        if field == "/body_mesh_required" {
            recipe["body_mesh_required"] = bad;
        } else {
            *recipe.pointer_mut(field).unwrap() = bad;
        }
        fs::write(&input, serde_json::to_vec(&recipe).unwrap()).unwrap();
        assert!(
            !run("export-charted-pair", &input, &out, &[])
                .status
                .success(),
            "{field}"
        );
        assert!(!out.exists());
    }
    fs::write(&input, serde_json::to_vec(&value).unwrap()).unwrap();
    fs::create_dir(&out).unwrap();
    fs::write(out.join("sentinel"), "keep").unwrap();
    assert!(
        !run("export-charted-pair", &input, &out, &[])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(out.join("sentinel")).unwrap(), "keep");
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
}
