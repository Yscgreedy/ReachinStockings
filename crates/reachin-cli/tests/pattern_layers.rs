use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const INPUT: &str = include_str!("fixtures/pattern-layers.json");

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
