use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const INPUT: &str = include_str!("../fixtures/pattern-layers.json");

fn setup(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "pattern-{name}-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("input"), INPUT).unwrap();
    root
}
fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .current_dir(root)
        .args(["pattern-layers", "--input"])
        .args(args)
        .output()
        .unwrap()
}
fn ok(root: &Path, args: &[&str]) -> Value {
    let out = run(root, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn pixels(path: PathBuf) -> Vec<u8> {
    let mut reader = png::Decoder::new(fs::File::open(path).unwrap())
        .read_info()
        .unwrap();
    let mut bytes = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut bytes).unwrap();
    bytes
}
fn package(root: PathBuf) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
    fs::read_dir(root)
        .unwrap()
        .map(|f| {
            let f = f.unwrap();
            (f.file_name(), fs::read(f.path()).unwrap())
        })
        .collect()
}

#[test]
fn copy_order_and_reopen_match_cold_render() {
    let root = setup("copy");
    ok(&root, &["input", "--out", "base"]);
    let result = ok(
        &root,
        &[
            "base/layers.json",
            "--copy",
            "accent",
            "dup",
            "--order",
            r#"["dup","accent","dots"]"#,
            "--out",
            "new",
        ],
    );
    let steps = &result["steps"];
    assert_eq!(steps[0]["left"]["sampler_calls"], 8192);
    assert_eq!(steps[1]["left"]["rebuilt"], json!(["dup"]));
    assert_eq!(steps[2]["left"]["sampler_calls"], 0);
    assert_eq!(steps[2]["left"]["recomposed"], true);
    assert_eq!(steps[2]["right"]["recomposed"], false);
    let saved: Value =
        serde_json::from_slice(&fs::read(root.join("new/layers.json")).unwrap()).unwrap();
    assert_eq!(
        saved["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["dup", "accent", "dots"]
    );
    ok(&root, &["new/layers.json", "--out", "cold"]);
    assert_eq!(package(root.join("new")).len(), 7);
    assert_eq!(package(root.join("new")), package(root.join("cold")));
    // Pixel (3,2) lies in a fully covered dot. Right has dots alone.
    let i = 2 * 64 + 3;
    assert_eq!(pixels(root.join("base/right-mask.png"))[i], 128);
    let rgba = |p: &str| pixels(root.join(p))[4 * i..4 * i + 4].to_vec();
    assert_eq!(rgba("base/right-dye.png"), [64, 0, 0, 64]);
    assert_eq!(rgba("base/right-craft.png"), [32, 0, 0, 0]);
    assert_eq!(rgba("base/left-dye.png"), [0, 0, 255, 255]);
    assert_eq!(rgba("new/left-dye.png"), [64, 0, 191, 255]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn edit_reuses_masks_and_evicts_only_changed_side() {
    let root = setup("edit");
    let mut doc: Value = serde_json::from_str(INPUT).unwrap();
    doc["layers"][1]["dye"]["weight"] = json!(0.25);
    doc["layers"][1]["craft_intensity"] = json!(0.125);
    doc["layers"][1]["mask_gain"] = json!(0.75);
    fs::write(root.join("tint"), doc.to_string()).unwrap();
    doc["layers"][1]["transform"]["offset"] = json!([0.02, 0]);
    fs::write(root.join("move"), doc.to_string()).unwrap();
    let steps = &ok(
        &root,
        &[
            "input", "--edit", "input", "--edit", "tint", "--edit", "move", "--out", "warm",
        ],
    )["steps"];
    assert_eq!(steps[1]["left"]["recomposed"], false);
    assert_eq!(steps[2]["left"]["recomposed"], true);
    assert_eq!(steps[2]["left"]["reused"], json!(["accent", "dots"]));
    assert_eq!(steps[2]["left"]["sampler_calls"], 0);
    assert_eq!(steps[3]["left"]["sampler_calls"], 4096);
    assert_eq!(steps[3]["left"]["rebuilt"], json!(["accent"]));
    for i in 1..4 {
        assert_eq!(steps[i]["right"]["sampler_calls"], 0);
        assert_eq!(steps[i]["right"]["recomposed"], false);
    }
    ok(&root, &["move", "--out", "cold"]);
    assert_eq!(package(root.join("warm")), package(root.join("cold")));
    for layer in doc["layers"].as_array_mut().unwrap() {
        layer["enabled"] = json!(false);
    }
    fs::write(root.join("disabled"), doc.to_string()).unwrap();
    doc["layers"] = json!([]);
    fs::write(root.join("empty"), doc.to_string()).unwrap();
    ok(&root, &["input", "--edit", "disabled", "--out", "off"]);
    ok(&root, &["empty", "--out", "blank"]);
    for side in ["left", "right"] {
        for kind in ["mask", "craft", "dye"] {
            let name = format!("{side}-{kind}.png");
            let data = pixels(root.join("off").join(&name));
            assert!(data.iter().all(|b| *b == 0));
            assert_eq!(data, pixels(root.join("blank").join(name)));
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn layout_refuses_invalid_patches_without_publishing() {
    let root = setup("layout-refusal");
    ok(&root, &["input", "--out", "saved"]);
    let before = package(root.join("saved"));
    let large = format!("{{{}}}", " ".repeat(1023));
    for (id, patch, reason) in [
        ("absent", r#"{"mirror_u":true}"#, "unknown layout layer"),
        ("accent", "{}", "at least one field"),
        ("accent", "[]", "must be a JSON object"),
        ("accent", &large, "at most 1024 bytes"),
        ("accent", r#"{"scope":"right"}"#, "unknown field"),
        ("accent", r#"{"mirror_u":true,"mirror_u":false}"#, "duplicate field"),
        ("accent", r#"{"mirror_u":null}"#, "invalid layout patch"),
        ("accent", r#"{"rotation_deg":1e999}"#, "invalid layout patch"),
        ("accent", r#"{"offset":[0]}"#, "invalid layout patch"),
        ("accent", r#"{"offset":[1e6,0]}"#, "invalid scope, region or 2D transform"),
        ("accent", r#"{"scale":[0,1]}"#, "invalid scope, region or 2D transform"),
        ("accent", r#"{"rotation_deg":1e6}"#, "invalid scope, region or 2D transform"),
        ("accent", r#"{"address":["clamp","repeat"]}"#, "invalid layout patch"),
    ] {
        let out = run(&root, &[
            "saved/layers.json", "--layout", "accent", r#"{"offset":[0.125,0]}"#,
            "--layout", id, patch, "--out", "bad",
        ]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && stderr.contains(reason), "{patch}: {stderr}");
        assert!(!root.join("bad").exists());
        assert_eq!(package(root.join("saved")), before);
    }
    assert!(!run(&root, &[
        "saved/layers.json", "--layout", "accent", r#"{"mirror_v":true}"#, "--out", "saved",
    ]).status.success());
    assert_eq!(package(root.join("saved")), before);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn bad_edits_and_unavailable_masks_leave_prior_files_intact() {
    let root = setup("reject");
    ok(&root, &["input", "--out", "saved"]);
    let before = package(root.join("saved"));
    let mut doc: Value = serde_json::from_str(INPUT).unwrap();
    let key = json!({"id":"image","revision":1});
    doc["layers"][1]["source"] = json!({"kind":"asset","key":key});
    doc["assets"] = json!([{"key":key,"kind":"png_mask","encoding":"linear_gray","content_sha256":"a".repeat(64)}]);
    fs::write(root.join("external"), doc.to_string()).unwrap();
    let out = run(
        &root,
        &["saved/layers.json", "--edit", "external", "--out", "bad"],
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("external mask unavailable"));
    fs::write(
        root.join("invalid"),
        INPUT.replace("\"version\": 1", "\"version\": 2"),
    )
    .unwrap();
    for args in [
        &["input", "--edit", "invalid", "--out", "bad"][..],
        &["input", "--order", r#"["dots","dots"]"#, "--out", "bad"],
        &["input", "--out", "saved"],
    ] {
        assert!(!run(&root, args).status.success());
        assert!(!root.join("bad").exists());
        assert_eq!(before, package(root.join("saved")));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn cached_pixels_match_checked_point_evaluator_for_all_builtins() {
    use reachin_core::{
        PatternType,
        pattern_layer::{
            MaskValue, PatternLayers, PatternSource, SamplePoint,
            preview::{Preview, SIZE},
        },
        wardrobe::Scope,
    };
    use reachin_textile::baker::builtin_design_mask;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let mut preview = Preview::new(Scope::Left, |pattern, uv| {
        CALLS.fetch_add(1, Ordering::Relaxed);
        builtin_design_mask(pattern, uv)
    })
    .unwrap();
    let mut doc: PatternLayers = serde_json::from_str(INPUT).unwrap();
    for pattern in PatternType::ALL {
        let mut layers = doc.layers().to_vec();
        layers[0].source = PatternSource::Builtin { pattern };
        layers[0].transform.rotation_deg = 90.0;
        layers[0].transform.mirror_u = true;
        doc.replace_content(vec![], layers).unwrap();
        preview.update(&doc).unwrap();
        CALLS.store(0, Ordering::Relaxed);
        assert!(!preview.update(&doc).unwrap().recomposed);
        assert_eq!(CALLS.load(Ordering::Relaxed), 0);
        for (i, pixel) in preview.pixels().iter().enumerate() {
            let point = SamplePoint {
                piece_id: doc.piece_id(),
                side: Scope::Left,
                design_uv: [i % SIZE, i / SIZE].map(|n| (n as f64 + 0.5) / SIZE as f64),
            };
            let values: Vec<_> = doc
                .mask_requests(&point)
                .unwrap()
                .into_iter()
                .map(|request| {
                    let PatternSource::Builtin { pattern } = request.source else {
                        unreachable!()
                    };
                    MaskValue {
                        coverage: builtin_design_mask(pattern, request.source_uv).into(),
                        request,
                    }
                })
                .collect();
            assert_eq!(pixel, &doc.evaluate(&point, &values).unwrap());
        }
    }
}

fn image(color: png::ColorType, width: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, 2);
    enc.set_color(color);
    enc.write_header().unwrap().write_image_data(data).unwrap();
    out
}

fn hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn external(sha: &str) -> Value {
    let mut doc: Value = serde_json::from_str(INPUT).unwrap();
    for (i, id, side, encoding) in [
        (0, "a", "right", "linear_alpha"),
        (1, "g", "left", "linear_gray"),
    ] {
        let key = json!({"id":id,"revision":1});
        doc["assets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"key":key,"kind":"png_mask","encoding":encoding,"content_sha256":sha}));
        let layer = &mut doc["layers"][i];
        layer["scope"] = json!(side);
        layer["mask_gain"] = json!(1);
        layer["source"] = json!({"kind":"asset","key":key});
    }
    doc
}

#[test]
fn png_plane_centres_and_address_edges() {
    let root = setup("planes");
    let data = image(
        png::ColorType::GrayscaleAlpha,
        2,
        &[17, 0, 49, 255, 95, 32, 127, 64],
    );
    let sha = hash(&data);
    fs::write(root.join("source"), &data).unwrap();
    let mut doc = external(&sha);
    fs::write(root.join("doc"), doc.to_string()).unwrap();
    ok(&root, &["doc", "--png", &sha, "source", "--out", "out"]);
    assert_eq!(package(root.join("out")).len(), 8);
    for (side, plane) in [("left", [17, 49, 95, 127]), ("right", [0, 255, 32, 64])] {
        let mask = pixels(root.join(format!("out/{side}-mask.png")));
        for (i, v) in mask.into_iter().enumerate() {
            assert_eq!(v, plane[(i / 2048) * 2 + (i % 64) / 32]);
        }
    }
    // Exact u = 1 at x=47 and u=0 at x=15. y=0 stays in the first row.
    for layer in doc["layers"].as_array_mut().unwrap() {
        layer["transform"]["offset"] = json!([-0.0078125, 0]);
        layer["transform"]["scale"] = json!([0.5, 1]);
    }
    doc["layers"][1]["transform"]["address"][0] = json!("outside_zero");
    fs::write(root.join("doc"), doc.to_string()).unwrap();
    ok(&root, &["doc", "--png", &sha, "source", "--out", "edges"]);
    let left = pixels(root.join("edges/left-mask.png"));
    let right = pixels(root.join("edges/right-mask.png"));
    assert_eq!(
        [14, 15, 30, 31, 47, 48].map(|x| left[x]),
        [0, 17, 17, 49, 49, 0]
    );
    assert_eq!(
        [14, 15, 30, 31, 47, 48].map(|x| right[x]),
        [255, 0, 0, 255, 0, 0]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn png_edit_cache_and_cold_package() {
    let root = setup("png-edits");
    let data = image(png::ColorType::GrayscaleAlpha, 1, &[128, 0, 64, 127]);
    let gray = image(png::ColorType::Grayscale, 1, &[0, 255]);
    let a = hash(&data);
    let b = hash(&gray);
    fs::write(root.join("source"), &data).unwrap();
    fs::write(root.join("changed"), &gray).unwrap();
    let mut doc = external(&a);
    let mut extra = serde_json::from_str::<Value>(INPUT).unwrap()["layers"][1].clone();
    extra["id"] = json!("base");
    doc["layers"].as_array_mut().unwrap().push(extra);
    fs::write(root.join("start"), doc.to_string()).unwrap();
    doc["layers"][1]["dye"]["color_linear_rgb"] = json!([0, 1, 0]);
    fs::write(root.join("color"), doc.to_string()).unwrap();
    doc["assets"][1]["key"]["revision"] = json!(2);
    doc["layers"][1]["source"]["key"]["revision"] = json!(2);
    fs::write(root.join("rev"), doc.to_string()).unwrap();
    doc["assets"][1]["content_sha256"] = json!(b);
    fs::write(root.join("change"), doc.to_string()).unwrap();
    let result = ok(
        &root,
        &[
            "start",
            "--png",
            &a,
            "source",
            "--edit",
            "color",
            "--png",
            &a,
            "source",
            "--order",
            r#"["base","dots","accent"]"#,
            "--edit",
            "rev",
            "--png",
            &a,
            "source",
            "--edit",
            "change",
            "--png",
            &a,
            "source",
            "--png",
            &b,
            "changed",
            "--out",
            "out",
        ],
    );
    let steps = result["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 5);
    for step in &steps[1..] {
        assert_eq!(step["right"]["sampler_calls"], 0);
        assert_eq!(step["right"]["recomposed"], false);
        assert_eq!(step["left"]["recomposed"], true);
    }
    for step in &steps[1..3] {
        assert_eq!(step["left"]["sampler_calls"], 0);
    }
    for step in &steps[3..] {
        assert_eq!(step["left"]["rebuilt"], json!(["accent"]));
        assert_eq!(step["left"]["sampler_calls"], 4096);
        assert_eq!(step["left"]["reused"], json!(["base"]));
    }
    for (path, sha, bytes) in [("source", a, data), ("changed", b, gray)] {
        fs::remove_file(root.join(path)).unwrap();
        assert_eq!(
            fs::read(root.join(format!("out/png-mask-v1-{sha}.png"))).unwrap(),
            bytes
        );
    }
    ok(&root, &["out/layers.json", "--out", "cold"]);
    let saved = package(root.join("out"));
    assert_eq!(saved.len(), 9);
    assert_eq!(saved, package(root.join("cold")));
    assert!(
        !run(&root, &["out/layers.json", "--out", "out"])
            .status
            .success()
    );
    assert_eq!(saved, package(root.join("out")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn png_rejections_do_not_publish_or_overwrite() {
    use png::ColorType::*;
    let root = setup("png-errors");
    ok(&root, &["input", "--out", "saved"]);
    let original = package(root.join("saved"));
    let good = image(GrayscaleAlpha, 1, &[7, 8, 9, 10]);
    let mut sixteen = Vec::new();
    let mut encoder = png::Encoder::new(&mut sixteen, 1, 1);
    encoder.set_depth(png::BitDepth::Sixteen);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[0, 255])
        .unwrap();
    let mut corrupt = good.clone();
    corrupt[29] ^= 1;
    let reject = |doc: Value, args: &[&str], reason: &str| {
        fs::write(root.join("doc"), doc.to_string()).unwrap();
        for dest in ["saved", "new"] {
            let mut command = vec!["input", "--edit", "doc"];
            command.extend_from_slice(args);
            command.extend(["--out", dest]);
            let result = run(&root, &command);
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && err.contains(reason),
                "{reason}: {err}"
            );
            assert_eq!(package(root.join("saved")), original);
            assert!(!root.join("new").exists());
        }
    };
    for (bytes, reason) in [
        (b"<svg/>".to_vec(), "signature"),
        (good[..good.len() - 1].to_vec(), "truncated"),
        (corrupt, "CRC"),
        (sixteen, "8-bit"),
        (vec![0; 4194305], "4 MiB"),
        (image(Grayscale, 2049, &[0; 4098]), "2048"),
        (image(Rgb, 1, &[0; 6]), "no RGB luminance"),
        (image(Grayscale, 1, &[0; 2]), "LinearAlpha"),
        (image(Rgba, 1, &[0; 8]), "LinearGray"),
    ] {
        let sha = hash(&bytes);
        fs::write(root.join("bad"), bytes).unwrap();
        reject(external(&sha), &["--png", &sha, "bad"], reason);
    }
    let sha = hash(&good);
    let mut doc = external(&sha);
    reject(doc.clone(), &["--png", &sha, "bad"], "SHA-256 mismatch");
    reject(doc.clone(), &[], "external mask unavailable");
    reject(
        doc.clone(),
        &["--png", &sha, "bad", "--png", &sha, "bad"],
        "duplicate",
    );
    reject(doc.clone(), &["--png", "other", "bad"], "unknown");
    let sibling = root.join(format!("png-mask-v1-{sha}.png"));
    fs::write(&sibling, b"tampered").unwrap();
    reject(doc.clone(), &[], "SHA-256 mismatch");
    fs::write(&sibling, good).unwrap();
    doc["assets"][0]["kind"] = json!("svg_mask");
    doc["assets"][0]["encoding"] = json!("linear_coverage");
    reject(doc.clone(), &[], "unsupported mask kind");
    doc["assets"][0]["kind"] = json!("tiff");
    reject(doc, &[], "unknown variant");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn decoder_version_invalidates_external_rasters_only() {
    use reachin_core::{
        pattern_layer::{
            MaskAsset, PatternLayers,
            preview::{AssetSampler, Preview},
        },
        wardrobe::Scope,
    };
    use reachin_textile::baker::builtin_design_mask;
    struct Counter(&'static str, std::cell::Cell<usize>);
    impl AssetSampler for Counter {
        fn version(&self) -> &'static str {
            self.0
        }
        fn sample(&self, _: &MaskAsset, _: [f64; 2]) -> Result<f32, String> {
            self.1.set(self.1.get() + 1);
            Ok(0.5)
        }
    }
    let mut data = external(&"a".repeat(64));
    data["layers"][0] = serde_json::from_str::<Value>(INPUT).unwrap()["layers"][0].clone();
    let mut preview = Preview::new(Scope::Left, builtin_design_mask).unwrap();
    let mut counter = Counter("v1", Default::default());
    let update = |p: &mut Preview, d: &Value, s: &Counter| {
        let doc: PatternLayers = serde_json::from_value(d.clone()).unwrap();
        p.update_with_assets(&doc, Some(s)).unwrap()
    };
    update(&mut preview, &data, &counter);
    assert_eq!(counter.1.replace(0), 4096);
    data["layers"][1]["dye"]["weight"] = json!(0.3);
    update(&mut preview, &data, &counter);
    data["layers"].as_array_mut().unwrap().reverse();
    update(&mut preview, &data, &counter);
    assert_eq!(counter.1.get(), 0);
    counter.0 = "v2";
    let work = update(&mut preview, &data, &counter);
    assert_eq!(counter.1.get(), 4096);
    assert_eq!(work.rebuilt, ["accent"]);
    assert_eq!(work.reused, ["dots"]);
}

#[test]
fn rgba_uses_only_explicit_alpha() {
    let root = setup("rgba");
    let bytes = image(png::ColorType::Rgba, 1, &[0, 0, 0, 203, 255, 255, 255, 1]);
    let sha = hash(&bytes);
    let mut doc = external(&sha);
    doc["assets"][1]["encoding"] = json!("linear_alpha");
    fs::write(root.join("doc"), doc.to_string()).unwrap();
    fs::write(root.join("source"), bytes).unwrap();
    ok(&root, &["doc", "--png", &sha, "source", "--out", "saved"]);
    for side in ["left", "right"] {
        let values = pixels(root.join(format!("saved/{side}-mask.png")));
        assert_eq!(values, [vec![203; 2048], vec![1; 2048]].concat());
    }
    fs::remove_dir_all(root).unwrap();
}

// Write valid chunk CRCs even for malformed image streams. Splitting after the
// first byte puts the zlib header itself across the IDAT boundary.
fn gray_pixel(stream: &[u8], split: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut writer = png::Encoder::new(&mut bytes, 1, 1).write_header().unwrap();
    let mut rest = stream;
    if split {
        writer.write_chunk(png::chunk::IDAT, &stream[..1]).unwrap();
        rest = &stream[1..];
    }
    writer.write_chunk(png::chunk::IDAT, rest).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn png_requires_exact_filtered_bytes_and_completed_zlib_stream() {
    let root = setup("png-stream");
    let valid = fdeflate::compress_to_vec(&[0, 159]);
    let mut trailing = valid.clone();
    trailing.extend_from_slice(b"extra");
    let mut corrupt = valid.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    for (name, stream, split, error) in [
        ("split", valid.clone(), true, None),
        ("trailing", trailing, false, None),
        (
            "extra",
            fdeflate::compress_to_vec(b"\x00\x9fextra"),
            false,
            Some("scanline length"),
        ),
        (
            "long",
            fdeflate::compress_to_vec(&vec![0; 1024 * 1024]),
            true,
            Some("scanline length"),
        ),
        (
            "short",
            fdeflate::compress_to_vec(&[0]),
            true,
            Some("scanline length"),
        ),
        (
            "truncated",
            valid[..valid.len() - 1].to_vec(),
            true,
            Some("zlib"),
        ),
        ("adler", corrupt, false, Some("zlib")),
    ] {
        let bytes = gray_pixel(&stream, split);
        let sha = hash(&bytes);
        let mut doc = external(&sha);
        doc["assets"][0]["encoding"] = json!("linear_gray");
        fs::write(root.join("doc"), doc.to_string()).unwrap();
        fs::write(root.join("pixel.png"), bytes).unwrap();
        let args = ["doc", "--png", &sha, "pixel.png", "--out", name];
        if let Some(reason) = error {
            let result = run(&root, &args);
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && err.contains(reason),
                "{name}: {err}"
            );
            assert!(!root.join(name).exists());
        } else {
            ok(&root, &args);
            assert_eq!(
                pixels(root.join(name).join("left-mask.png")),
                vec![159; 4096]
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
}

fn rgb_doc(sha: &str, encoding: &str) -> Value {
    let mut doc = external(sha);
    doc["assets"][1]["encoding"] = json!(encoding);
    doc
}

#[test]
fn rgba_luminance_edit_is_local_and_reopens_without_source() {
    let root = setup("rgba-luma");
    let bytes = image(
        png::ColorType::Rgba,
        2,
        &[
            128, 128, 128, 0, 255, 0, 0, 127, 0, 255, 0, 17, 0, 0, 255, 255,
        ],
    );
    let sha = hash(&bytes);
    fs::write(root.join("source"), &bytes).unwrap();
    let mut doc = rgb_doc(&sha, "linear_rgb_luminance_v1");
    fs::write(root.join("linear"), doc.to_string()).unwrap();
    ok(
        &root,
        &["linear", "--png", &sha, "source", "--out", "first"],
    );
    doc["assets"][1]["encoding"] = json!("srgb_luminance_v1");
    fs::write(root.join("srgb"), doc.to_string()).unwrap();
    doc["assets"][1]["key"]["revision"] = json!(2);
    doc["layers"][1]["source"]["key"]["revision"] = json!(2);
    fs::write(root.join("rev"), doc.to_string()).unwrap();
    let result = ok(
        &root,
        &[
            "first/layers.json",
            "--edit",
            "srgb",
            "--png",
            &sha,
            "source",
            "--edit",
            "rev",
            "--png",
            &sha,
            "source",
            "--out",
            "saved",
        ],
    );
    for i in [1, 2] {
        let step = &result["steps"][i];
        assert_eq!(step["left"]["rebuilt"], json!(["accent"]));
        assert_eq!(step["left"]["sampler_calls"], 4096);
        assert_eq!(step["right"]["reused"], json!(["dots"]));
        assert_eq!(step["right"]["recomposed"], false);
    }
    for (path, expected) in [
        ("first/left-mask.png", [128, 54, 182, 18]),
        ("saved/left-mask.png", [55, 54, 182, 18]),
        ("saved/right-mask.png", [0, 127, 17, 255]),
    ] {
        for (i, v) in pixels(root.join(path)).into_iter().enumerate() {
            assert_eq!(v, expected[(i / 2048) * 2 + (i % 64) / 32]);
        }
    }
    fs::remove_file(root.join("source")).unwrap();
    fs::remove_dir_all(root.join("first")).unwrap();
    assert_eq!(
        fs::read(root.join(format!("saved/png-mask-v1-{sha}.png"))).unwrap(),
        bytes
    );
    ok(&root, &["saved/layers.json", "--out", "cold"]);
    assert_eq!(package(root.join("saved")).len(), 8);
    assert_eq!(package(root.join("saved")), package(root.join("cold")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rgb_decodes_each_component_before_weighting() {
    let root = setup("rgb");
    let bytes = image(png::ColorType::Rgb, 1, &[64, 128, 192, 10, 11, 12]);
    let sha = hash(&bytes);
    let mut doc = rgb_doc(&sha, "srgb_luminance_v1");
    doc["assets"][0]["encoding"] = json!("linear_rgb_luminance_v1");
    fs::write(root.join("doc"), doc.to_string()).unwrap();
    fs::write(root.join("source"), bytes).unwrap();
    ok(&root, &["doc", "--png", &sha, "source", "--out", "out"]);
    assert_eq!(
        pixels(root.join("out/left-mask.png")),
        [vec![52; 2048], vec![1; 2048]].concat()
    );
    assert_eq!(
        pixels(root.join("out/right-mask.png")),
        [vec![119; 2048], vec![11; 2048]].concat()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn luminance_refuses_profiles_invalid_edits_and_fallback() {
    use png::ColorType::*;
    let root = setup("luminance-errors");
    let good = image(Rgba, 1, &[100; 8]);
    let sha = hash(&good);
    let doc = rgb_doc(&sha, "srgb_luminance_v1");
    fs::write(root.join("doc"), doc.to_string()).unwrap();
    fs::write(root.join(format!("png-mask-v1-{sha}.png")), &good).unwrap();
    ok(&root, &["doc", "--out", "saved"]);
    let prior = package(root.join("saved"));
    let reject = |text: String, digest: &str, bytes: &[u8], reason: &str| {
        fs::write(root.join("edit"), text).unwrap();
        fs::write(root.join("bad"), bytes).unwrap();
        for dest in ["saved", "new"] {
            let result = run(
                &root,
                &[
                    "saved/layers.json",
                    "--edit",
                    "edit",
                    "--png",
                    digest,
                    "bad",
                    "--out",
                    dest,
                ],
            );
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && err.contains(reason),
                "{reason}: {err}"
            );
            assert_eq!(package(root.join("saved")), prior);
            assert!(!root.join("new").exists());
        }
    };
    // A verified previous image and a valid sibling must not rescue a bad mapping.
    reject(doc.to_string(), &sha, b"wrong", "SHA-256 mismatch");
    reject(
        doc.to_string()
            .replace("srgb_luminance_v1", "srgb_luminance_v2"),
        &sha,
        &good,
        "unknown variant",
    );
    let mut invalid = doc.clone();
    invalid["assets"][1]["profile"] = json!("display-p3");
    reject(invalid.to_string(), &sha, &good, "unknown field");
    reject(
        doc.to_string()
            .replace("\"mask_gain\":1", "\"mask_gain\":1e999"),
        &sha,
        &good,
        "out of range",
    );
    let mut tagged = Vec::new();
    let mut enc = png::Encoder::new(&mut tagged, 1, 1);
    enc.set_color(Rgba);
    let mut writer = enc.write_header().unwrap();
    writer.write_chunk(png::chunk::sRGB, &[0]).unwrap();
    writer.write_image_data(&[0; 4]).unwrap();
    writer.finish().unwrap();
    for (bytes, reason) in [
        (tagged, "unsupported or misplaced PNG chunk"),
        (image(Rgba, 2049, &[0; 2049 * 8]), "2048"),
        (image(GrayscaleAlpha, 1, &[0; 4]), "SrgbLuminanceV1"),
    ] {
        let digest = hash(&bytes);
        reject(
            rgb_doc(&digest, "srgb_luminance_v1").to_string(),
            &digest,
            &bytes,
            reason,
        );
    }
    fs::remove_dir_all(root).unwrap();
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
<path d="M-1 0 H31 V32 H-1 Z" fill="#000000" transform="translate(1 0)"/>
<path d="M16 16 L32 16 V32 H16 Z" fill="#ffffff" fill-opacity="0.5" transform="scale(2 2)"/>
</svg>"##;

fn mixed(svg: &str, png: &str) -> Value {
    let mut doc = external(png);
    doc["assets"][1]["kind"] = json!("svg_mask");
    doc["assets"][1]["encoding"] = json!("linear_coverage");
    doc["assets"][1]["content_sha256"] = json!(svg);
    doc
}

#[test]
fn svg_matches_png_and_reopens_with_side_local_edits() {
    let root = setup("svg-mixed");
    let data = image(
        png::ColorType::GrayscaleAlpha,
        2,
        &[0, 255, 255, 0, 255, 0, 0, 128],
    );
    let png = hash(&data);
    let svg = hash(SVG.as_bytes());
    let mut doc = mixed(&svg, &png);
    fs::write(root.join("doc"), doc.to_string()).unwrap();
    fs::write(root.join("vector"), SVG).unwrap();
    fs::write(root.join("bitmap"), data).unwrap();
    ok(
        &root,
        &[
            "doc", "--svg", &svg, "vector", "--png", &png, "bitmap", "--out", "saved",
        ],
    );
    let mask = pixels(root.join("saved/left-mask.png"));
    assert_eq!(mask, pixels(root.join("saved/right-mask.png")));
    for (i, &v) in mask.iter().enumerate() {
        assert_eq!(v, [255, 0, 0, 128][i / 2048 * 2 + i % 64 / 32]);
    }
    fs::remove_file(root.join("vector")).unwrap();
    fs::remove_file(root.join("bitmap")).unwrap();
    let sibling = root.join(format!("saved/svg-mask-v1-{svg}.svg"));
    assert_eq!(fs::read_to_string(&sibling).unwrap(), SVG);
    ok(&root, &["saved/layers.json", "--out", "cold"]);
    assert_eq!(package(root.join("saved")), package(root.join("cold")));
    doc["layers"][1]["transform"]["mirror_u"] = json!(true);
    fs::write(root.join("edit"), doc.to_string()).unwrap();
    let work = ok(
        &root,
        &[
            "saved/layers.json",
            "--edit",
            "edit",
            "--png",
            &png,
            &format!("saved/png-mask-v1-{png}.png"),
            "--svg",
            &svg,
            sibling.to_str().unwrap(),
            "--out",
            "new",
        ],
    );
    assert_eq!(work["steps"][1]["left"]["rebuilt"], json!(["accent"]));
    assert_eq!(work["steps"][1]["right"]["recomposed"], false);
    for (i, v) in pixels(root.join("new/left-mask.png"))
        .into_iter()
        .enumerate()
    {
        assert_eq!(v, mask[i ^ 63]);
    }
    fs::remove_file(&sibling).unwrap();
    for reason in ["SVG unavailable", "SVG SHA-256 mismatch"] {
        let output = run(&root, &["saved/layers.json", "--out", "bad"]);
        assert!(
            !output.status.success() && String::from_utf8_lossy(&output.stderr).contains(reason)
        );
        assert!(!root.join("bad").exists());
        fs::write(&sibling, "tampered").unwrap();
    }
    fs::remove_dir_all(root).unwrap();
}

fn svg_only(text: &str) -> Value {
    let digest = hash(text.as_bytes());
    let mut doc = mixed(&digest, &digest);
    doc["assets"].as_array_mut().unwrap().remove(0);
    doc["layers"].as_array_mut().unwrap().remove(0);
    doc
}

#[test]
fn svg_fixed_subsamples_winding_opacity_and_content_invalidation() {
    let root = setup("svg-coverage");
    let a = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <path d="M0 0H1V1H0L0 0H1V1H0Z" fill-rule="evenodd" fill="#ff0000"/>
    <path d="M1 0L2 0L1 1Z" fill="#808080"/>
    <path d="M2 0H3V1H2Z" fill="#121212" fill-opacity="0.5"/>
    <path d="M2 0H3V1H2Z" fill="#ffffff" fill-opacity="0.5"/>
    </svg>"##;
    let b = a.replace("evenodd", "nonzero");
    for (name, text) in [("a", a), ("b", b.as_str())] {
        fs::write(root.join(name), svg_only(text).to_string()).unwrap();
        fs::write(root.join(format!("{name}.svg")), text).unwrap();
    }
    ok(
        &root,
        &["a", "--svg", &hash(a.as_bytes()), "a.svg", "--out", "first"],
    );
    assert_eq!(
        &pixels(root.join("first/left-mask.png"))[..3],
        &[0, 64, 191]
    );
    let report = ok(
        &root,
        &[
            "first/layers.json",
            "--edit",
            "b",
            "--svg",
            &hash(b.as_bytes()),
            "b.svg",
            "--out",
            "second",
        ],
    );
    assert_eq!(report["steps"][1]["left"]["sampler_calls"], 4096);
    assert_eq!(
        &pixels(root.join("second/left-mask.png"))[..3],
        &[255, 64, 191]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn svg_rejects_unsupported_or_excessive_content_before_publish() {
    let root = setup("svg-errors");
    let good = hash(SVG.as_bytes());
    fs::write(root.join("doc"), svg_only(SVG).to_string()).unwrap();
    fs::write(root.join("vector"), SVG).unwrap();
    ok(&root, &["doc", "--svg", &good, "vector", "--out", "saved"]);
    let prior = package(root.join("saved"));
    let reject = |doc: Value, text: &str, args: &[&str], why: &str| {
        fs::write(root.join("edit"), doc.to_string()).unwrap();
        fs::write(root.join("bad"), text).unwrap();
        for dest in ["saved", "new"] {
            let mut cmd = vec!["saved/layers.json", "--edit", "edit"];
            cmd.extend_from_slice(args);
            cmd.extend(["--out", dest]);
            let output = run(&root, &cmd);
            let err = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && err.contains(why),
                "{why}: {err}"
            );
            assert_eq!(package(root.join("saved")), prior);
            assert!(!root.join("new").exists());
        }
    };
    let polygon = SVG.lines().nth(1).unwrap();
    for (bad, why) in [
        (
            SVG.replace("</svg>", "<script>alert(1)</script></svg>"),
            "unsupported SVG content",
        ),
        (
            SVG.replace("</svg>", "<image href='https://invalid.test/a'/></svg>"),
            "unsupported SVG content",
        ),
        (format!("<!DOCTYPE svg>{SVG}"), "unsupported SVG content"),
        (SVG.replace("#000000", "&external;"), "without entities"),
        (SVG.replace("#000000", "url(file:///a)"), "solid SVG fill"),
        (
            SVG.replace("fill=", "onload='x' fill="),
            "unsupported SVG attribute",
        ),
        (
            SVG.replace("fill=", "stroke='red' fill="),
            "unsupported SVG attribute",
        ),
        (
            SVG.replace("fill=", "fill='#abcdef' fill="),
            "duplicate SVG attribute",
        ),
        (SVG.replace("M-1", "C-1"), "closed SVG polygon"),
        (SVG.replace("0.5", "1.1"), "fill-opacity"),
        (SVG.replace("scale(2 2)", "rotate(90)"), "translate"),
        (SVG.replace("0 0 64 64", "0 0 0 64"), "viewBox"),
        (SVG.replace("H31", "HNaN"), "decimal"),
        (SVG.replace("H31", "H4096"), "transformed coordinate"),
        (SVG.replace("H31", &"H31 ".repeat(260)), "256 vertices"),
        (SVG.replace(polygon, &polygon.repeat(33)), "32 paths"),
        (" ".repeat(65537), "64 KiB"),
    ] {
        let sha = hash(bad.as_bytes());
        reject(svg_only(&bad), &bad, &["--svg", &sha, "bad"], why);
    }
    let mut excess = svg_only(SVG);
    excess["assets"] = Value::Array(
        (0..9)
            .map(|i| {
                json!({
                    "key": {"id":format!("id{i}"), "revision":1},
                    "kind":"svg_mask", "encoding":"linear_coverage",
                    "content_sha256":format!("{:064x}",i+1)
                })
            })
            .collect(),
    );
    excess["layers"] = json!([]);
    reject(excess, SVG, &[], "8 distinct resources");
    reject(
        svg_only(SVG),
        SVG,
        &["--png", &good, "bad"],
        "unknown or duplicate PNG mapping",
    );
    reject(
        svg_only(SVG),
        SVG,
        &["--svg", &good, "bad", "--svg", &good, "bad"],
        "duplicate SVG",
    );
    fs::write(root.join(format!("svg-mask-v1-{good}.svg")), SVG).unwrap();
    reject(
        svg_only(SVG),
        "tampered",
        &["--svg", &good, "bad"],
        "SHA-256 mismatch",
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn png_raster_survives_adding_and_removing_svg_on_other_side() {
    let root = setup("png-svg-cache");
    let bytes = image(png::ColorType::GrayscaleAlpha, 1, &[30, 50, 90, 200]);
    let png = hash(&bytes);
    let svg = hash(SVG.as_bytes());
    fs::write(root.join(format!("png-mask-v1-{png}.png")), bytes).unwrap();
    fs::write(root.join(format!("svg-mask-v1-{svg}.svg")), SVG).unwrap();
    fs::write(root.join("png"), external(&png).to_string()).unwrap();
    fs::write(root.join("mixed"), mixed(&svg, &png).to_string()).unwrap();
    let result = ok(&root, &["png", "--edit", "mixed", "--edit", "png", "--out", "out"]);
    assert_eq!(result["steps"].as_array().unwrap().len(), 3);
    for step in &result["steps"].as_array().unwrap()[1..] {
        assert_eq!(step["right"]["reused"], json!(["dots"]));
        assert_eq!(step["right"]["sampler_calls"], 0);
        assert_eq!(step["right"]["recomposed"], false);
        assert_eq!(step["left"]["rebuilt"], json!(["accent"]));
    }
    ok(&root, &["png", "--out", "cold"]);
    assert_eq!(package(root.join("out")), package(root.join("cold")));
    fs::remove_dir_all(root).unwrap();
}
