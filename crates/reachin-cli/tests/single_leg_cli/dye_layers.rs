use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};

const MASK: [[u8; 4]; 4] = [[255,0,0,51], [0,255,0,255], [96,0,255,0], [128,128,128,127]];
const TINT: [f64;3] = [0.04, 0.65, 0.21];
const TOP: [f64;3] = [0.77, 0.03, 0.08];

fn file_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn fixture(dir: &Path) -> (Value, std::path::PathBuf, std::path::PathBuf) {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(MASK.as_flattened()).unwrap();
        writer.finish().unwrap();
    }
    let digest = file_digest(&png);
    let png_path = dir.join(format!("png-mask-v1-{digest}.png"));
    fs::write(&png_path, &png).unwrap();
    let path = dir.join("layers.json");
    let xf = |mirror_u| json!({"offset":[0,0],"scale":[1,1],"rotation_deg":0,
        "mirror_u":mirror_u,"mirror_v":false,"address":["outside_zero","outside_zero"]});
    let base_key = json!({"id":"fixture/alpha","revision":1});
    let top_key = json!({"id":"fixture/rgb","revision":2});
    let doc = json!({
        "version":1,"piece_id":"single-leg/piece","piece_scope":"both",
        "assets":[{"key":base_key,"kind":"png_mask","encoding":"linear_alpha","content_sha256":digest},
                  {"key":top_key,"kind":"png_mask","encoding":"srgb_luminance_v1","content_sha256":digest}],
        "layers":[
            {"id":"under","scope":"both","enabled":true,"source":{"kind":"asset","key":base_key},
             "region":{"kind":"full"},"transform":xf(false),"mask_gain":1.0,"dye":{"color_linear_rgb":TINT,"weight":1.0},
             "craft":"print","craft_intensity":0.0,"overlap":"over"},
            {"id":"over","scope":"left","enabled":true,"source":{"kind":"asset","key":top_key},
             "region":{"kind":"rect","min":[0.25,0.64],"max":[0.75,0.83]},"transform":xf(true),
             "mask_gain":0.70,"dye":{"color_linear_rgb":TOP,"weight":0.80},
             "craft":"print","craft_intensity":0.0,"overlap":"over"}
        ]});
    fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    (doc, path, png_path)
}

fn run_dye(input: &Path, layer_path: &Path, output: &Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("single-leg").arg("--wardrobe").arg(input.join("wardrobe.json"))
        .arg("--overrides").arg(input.join("leg_overrides.json"))
        .arg("--dye-layers").arg(layer_path).arg("--out").arg(output)
        .args(extra).output().unwrap()
}
fn ok(result: std::process::Output) {
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}
fn same_files(a: &Path, b: &Path) {
    let files = |p: &Path| fs::read_dir(p).unwrap().map(|entry| entry.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(files(a), files(b));
    for name in files(a) {
        assert!(fs::read(a.join(&name)).unwrap() == fs::read(b.join(&name)).unwrap(), "{name:?}");
    }
}
fn view_ranges(doc: &Value) -> Vec<(usize, usize)> {
    doc["bufferViews"].as_array().unwrap().iter().map(|v|
        (v["byteOffset"].as_u64().unwrap_or(0) as usize, uint(&v["byteLength"]))).collect()
}
fn png_rgba(png: &[u8]) -> Vec<u8> {
    let mut reader = png::Decoder::new(png).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width,info.height,info.color_type,info.bit_depth), (256,256,png::ColorType::Rgba,png::BitDepth::Eight));
    pixels
}
fn lc(s: f64) -> f64 {
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}
fn sc(l: f64) -> f64 {
    if l <= 0.0031308 { l*12.92 } else { 1.055*l.powf(1.0/2.4)-0.055 }
}
fn compare_glb(old: &Path, dyed: &Path, side: LegSide, cut: [f64;2]) -> usize {
    let (old, new) = base_view_compare(old, dyed);
    let mut dyed_texels = 0;
    let mut saturated = 0;
    for (i,(old, new)) in old.as_chunks::<4>().0.iter().zip(new.as_chunks::<4>().0).enumerate() {
        assert_eq!(old[3],new[3], "opacity changed at texel {i}");
        let [u, v] = [i%256,i/256].map(|x| (x as f64+0.5)/256.0);
        let a = if (cut[0]..=cut[1]).contains(&(1.0-v)) {
            f64::from(MASK[(v>=0.5) as usize*2+(u>=0.5) as usize][3])/255.0
        } else {0.0};
        let overlay = if side==LegSide::Left && (0.25..=0.75).contains(&u)
            && (0.64..=0.83).contains(&v) && (cut[0]..=cut[1]).contains(&(1.0-v)) {
            let px=MASK[(v>=0.5) as usize*2+(u<0.5) as usize];
            (0.2126*lc(f64::from(px[0])/255.0)+0.7152*lc(f64::from(px[1])/255.0)
                +0.0722*lc(f64::from(px[2])/255.0))*0.7*0.8
        } else {0.0};
        if a==0.0 && overlay==0.0 {
            assert_eq!(old, new, "identity texel {i}");
            continue;
        }
        dyed_texels += 1;
        for c in 0..3 {
            // The baseline PNG stores only the quantization cell of the
            // original linear yarn, not its exact pre-encoding value.
            let code=f64::from(old[c]);
            let predict=|q:f64| sc((lc(q.clamp(0.0,255.0)/255.0)*(1.0-a)+TINT[c]*a)*(1.0-overlay)+TOP[c]*overlay)*255.0;
            let lo=predict(code-0.5).round()-1.0;
            let hi=predict(code+0.5).round()+1.0;
            assert!((lo..=hi).contains(&f64::from(new[c])), "linear dye mismatch i={i} c={c}");
            if a==1.0 && overlay==0.0 {
                assert_eq!(new[c],(sc(TINT[c])*255.0).round() as u8,"opaque dye or flipped row");
                saturated += 1;
            }
        }
    }
    assert!(dyed_texels>5_000 && saturated>300);
    dyed_texels
}

#[test]
fn retained_png_dye_reaches_production_glb_without_changing_other_channels() {
    let work=root();
    for side in [LegSide::Left, LegSide::Right] {
        let dir=work.join(format!("{side:?}"));fs::create_dir(&dir).unwrap();
        let recipe=recipe(BuiltinMannequin::Cc0FemaleStandard);
        let cut=recipe.silhouette.coverage_bounds().map(f64::from);
        let other=if side==LegSide::Left {LegSide::Right}else{LegSide::Left};
        inputs(&dir,recipe,Some(other));
        let (_, layers, png)=fixture(&dir);
        let retained=dir.join("retained");
        ok(Command::new(env!("CARGO_BIN_EXE_reachin-cli")).arg("pattern-layers")
            .arg("--input").arg(&layers).arg("--out").arg(&retained).output().unwrap());
        fs::remove_file(layers).unwrap();
        fs::remove_file(&png).unwrap();
        // Preview rasters must not be involved in rendering.
        for name in ["left-mask.png","left-dye.png","right-dye.png","right-craft.png"] {
            fs::remove_file(retained.join(name)).unwrap();
        }
        let baseline=dir.join("base");
        let dyed=dir.join("dyed");
        ok(run(&dir,&baseline));
        ok(run_dye(&dir,&retained.join("layers.json"),&dyed,&[]));
        let m:Value=serde_json::from_slice(&fs::read(dyed.join("single_leg_manifest.json")).unwrap()).unwrap();
        let receipt=&m["dye_layers"];
        assert_eq!(receipt["selected_side"],json!(side));
        assert_eq!(receipt["macro_grid"],json!([256,256]));
        assert_eq!(receipt["resources"].as_array().unwrap().len(),1);
        assert_eq!(receipt["document_sha256"],file_digest(&fs::read(dyed.join("dye_layers.json")).unwrap()));
        assert_eq!(receipt["resources"][0]["sha256"],file_digest(&fs::read(dyed.join(png.file_name().unwrap())).unwrap()));
        for lod in 0..3 {
            let name=format!("stocking_lod{lod}.glb");
            assert_eq!(uint(&receipt["nonzero_dye_texels_in_cut_rows"]),
                compare_glb(&baseline.join(&name),&dyed.join(name),side,cut));
        }
        let repeat=dir.join("repeat");
        fs::remove_dir_all(retained).unwrap();
        ok(run_dye(&dyed,&dyed.join("dye_layers.json"),&repeat,&[]));
        same_files(&dyed,&repeat);
    }
    fs::remove_dir_all(work).unwrap();
}

#[test]
fn unsupported_dye_requests_never_publish_a_partial_package() {
    let dir=root();
    inputs(&dir,recipe(BuiltinMannequin::Cc0FemaleStandard),Some(LegSide::Right));
    let (doc,layers,png)=fixture(&dir);
    let output=dir.join("none");
    let fail = |expected:&str, extra:&[&str]| {
        let r=run_dye(&dir,&layers,&output,extra);
        assert!(!r.status.success());
        assert!(String::from_utf8_lossy(&r.stderr).contains(expected),"{expected}: {:?}",r.stderr);
        assert!(!output.exists());
    };
    for (key,value,expected) in [
        ("/piece_id",json!("wrong"),"dye_layers_binding"),
        ("/layers/0/craft_intensity",json!(0.1),"dye_layers_unsupported_layer"),
        ("/layers/0/dye",Value::Null,"dye_layers_unsupported_layer"),
        ("/layers/0/source",json!({"kind":"builtin","pattern":"polka_dot"}),"dye_layers_unsupported_layer"),
        ("/assets/0/encoding",json!("linear_gray"),"dye_layers_resources"),
    ] {
        let mut bad=doc.clone();*bad.pointer_mut(key).unwrap()=value;
        fs::write(&layers,bad.to_string()).unwrap();
        fail(expected,&[]);
    }
    let mut wrong_side=doc.clone();wrong_side["piece_scope"]=json!("right");
    for l in wrong_side["layers"].as_array_mut().unwrap() {l["scope"]=json!("right");}
    fs::write(&layers,wrong_side.to_string()).unwrap();fail("dye_layers_scope",&[]);
    fs::write(&layers,doc.to_string()).unwrap();
    fail("with --chart-retained-lods is not supported",&["--chart-map","no.json","--chart-retained-lods"]);
    fail("duplicate single-leg option",&["--dye-layers","duplicate.json"]);
    let original=fs::read(&png).unwrap();
    let mut changed=original.clone();changed[5]^=1;
    fs::write(&png,changed).unwrap();fail("PNG SHA-256 mismatch",&[]);
    fs::remove_file(&png).unwrap();fail("external mask unavailable",&[]);
    fs::write(&png,original).unwrap();
    let mut zero = doc;
    for layer in zero["layers"].as_array_mut().unwrap() {
        layer["dye"]["weight"] = json!(0.0);
    }
    fs::write(&layers,zero.to_string()).unwrap();
    let plain = dir.join("plain");
    ok(run(&dir,&plain));
    let zero_path = dir.join("zero");
    ok(run_dye(&dir,&layers,&zero_path,&[]));
    for lod in 0..3 {
        let name=format!("stocking_lod{lod}.glb");
        assert_eq!(fs::read(plain.join(&name)).unwrap(),fs::read(zero_path.join(name)).unwrap());
    }
    let manifest:Value=serde_json::from_slice(&fs::read(zero_path.join("single_leg_manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["dye_layers"]["nonzero_dye_texels_in_cut_rows"],0);
    fs::create_dir(&output).unwrap();
    fs::write(output.join("keep"),b"original").unwrap();
    let r=run_dye(&dir,&layers,&output,&[]);
    assert!(!r.status.success());
    assert_eq!(fs::read(output.join("keep")).unwrap(),b"original");
    assert_eq!(fs::read_dir(&output).unwrap().count(),1);
    fs::remove_dir_all(dir).unwrap();
}

fn gray_mask(dir: &Path, size: [u32; 2], mask: impl Fn(u32, u32) -> u8) -> String {
    let [w, h] = size;
    let pixels: Vec<_> = (0..h).flat_map(|y| (0..w).map({
        let mask = &mask;
        move |x| mask(x, y)
    })).collect();
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, w, h);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
    }
    let digest = file_digest(&png);
    fs::write(dir.join(format!("png-mask-v1-{digest}.png")), png).unwrap();
    digest
}

fn aligned_stack(dir: &Path) -> Value {
    // Under covers the even columns of a 512x256 PNG. The upper mask is
    // represented at half the second-axis resolution but its 512-wide
    // even-column pattern has the same x boundaries. Mirroring makes the
    // layers complementary in the open cells. At the center (exactly on
    // each boundary), nearest sampling picks the zero odd column in each
    // source, not an area sample.
    let under = gray_mask(dir, [512, 256], |x, _| if x % 2 == 0 { 255 } else { 0 });
    let over = gray_mask(dir, [512, 128], |x, _| if x % 2 == 0 { 255 } else { 0 });
    let layer = |id: &str, rgb: [f64; 3], mirror| json!({
        "id":id,"scope":"both","enabled":true,
        "source":{"kind":"asset","key":{"id":id,"revision":1}},
        "region":{"kind":"full"},
        "transform":{"offset":[0,0],"scale":[1,1],"rotation_deg":0,
         "mirror_u":mirror,"mirror_v":false,"address":["repeat","outside_zero"]},
        "mask_gain":1.0,"dye":{"color_linear_rgb":rgb,"weight":1.0},
        "craft":"print","craft_intensity":0.0,"overlap":"over"
    });
    json!({"version":1,"piece_id":"single-leg/piece","piece_scope":"both",
        "assets":[
            {"key":{"id":"under","revision":1},"kind":"png_mask","encoding":"linear_gray","content_sha256":under},
            {"key":{"id":"over","revision":1},"kind":"png_mask","encoding":"linear_gray","content_sha256":over}],
        "layers":[layer("under",[0.125,0.625,0.25],false),layer("over",[0.75,0.125,0.625],true)]})
}

fn base_view_compare(old: &Path, new: &Path) -> (Vec<u8>, Vec<u8>) {
    let (mut a, ab) = glb_read(old);
    let (mut b, bb) = glb_read(new);
    let tex = uint(&a["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["index"]);
    let img = uint(&a["textures"][tex]["source"]);
    let target = uint(&a["images"][img]["bufferView"]);
    let views_a = view_ranges(&a);
    let views_b = view_ranges(&b);
    assert_eq!(views_a.len(), views_b.len());
    let mut pngs = None;
    for (i, ((x,n),(y,m))) in views_a.into_iter().zip(views_b).enumerate() {
        if i == target {
            pngs = Some((png_rgba(&ab[x..x+n]), png_rgba(&bb[y..y+m])));
        } else {
            assert_eq!(&ab[x..x+n], &bb[y..y+m], "non-BaseColor BIN view {i} changed");
        }
    }
    for doc in [&mut a, &mut b] {
        for v in doc["bufferViews"].as_array_mut().unwrap() {
            v.as_object_mut().unwrap().remove("byteOffset");
        }
        doc["bufferViews"][target]["byteLength"] = json!(0);
        doc["buffers"][0]["byteLength"] = json!(0);
    }
    assert_eq!(a, b);
    pngs.unwrap()
}

#[test]
fn authored_mixed_mask_layout_survives_cold_reopen_and_production_dye() {
    let dir = root();
    inputs(&dir, recipe(BuiltinMannequin::Cc0FemaleStandard), Some(LegSide::Right));
    let (mut doc, layers, png_path) = fixture(&dir);
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path d="M0 8 H47 V48 H0 Z" fill="#ffffff"/></svg>"##;
    let sha = file_digest(svg.as_bytes());
    let svg_name = format!("svg-mask-v1-{sha}.svg");
    let svg_path = dir.join(&svg_name);
    fs::write(&svg_path, svg).unwrap();
    doc["assets"][1]["kind"] = json!("svg_mask");
    doc["assets"][1]["encoding"] = json!("linear_coverage");
    doc["assets"][1]["content_sha256"] = json!(sha);
    fs::write(&layers, doc.to_string()).unwrap();
    let author = |source: &Path, args: &[&str], output: &Path| {
        Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
            .arg("pattern-layers")
            .arg("--input")
            .arg(source)
            .args(args)
            .arg("--out")
            .arg(output)
            .output()
            .unwrap()
    };
    let base = dir.join("base-pattern");
    ok(author(&layers, &[], &base));
    let png_name = png_path.file_name().unwrap();
    let png_bytes = fs::read(&png_path).unwrap();
    fs::remove_file(&layers).unwrap();
    fs::remove_file(&svg_path).unwrap();
    fs::remove_file(&png_path).unwrap();

    let edited = dir.join("edited");
    let patch = r#"{"offset":[0.125,-0.125],"scale":[0.75,1.25],"rotation_deg":90,"mirror_v":true,"address":["repeat","outside_zero"]}"#;
    let flip = r#"{"mirror_u":false}"#;
    let result = author(
        &base.join("layers.json"),
        &["--layout", "over", patch, "--layout", "over", flip, "--layout", "over", flip],
        &edited,
    );
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    for step in &report["steps"].as_array().unwrap()[1..=2] {
        assert_eq!(step["left"]["rebuilt"], json!(["over"]));
        assert_eq!(step["left"]["reused"], json!(["under"]));
        // 32 columns × 12 rows in the unchanged authored rectangle.
        assert_eq!(step["left"]["sampler_calls"], 384);
        assert_eq!(step["right"]["sampler_calls"], 0);
        assert_eq!(step["right"]["recomposed"], false);
    }
    assert_eq!(report["steps"][3]["left"]["sampler_calls"], 0);
    assert_eq!(report["steps"][3]["left"]["recomposed"], false);
    let saved: Value = serde_json::from_slice(&fs::read(edited.join("layers.json")).unwrap()).unwrap();
    let mut expected: Value = serde_json::from_slice(&fs::read(base.join("layers.json")).unwrap()).unwrap();
    expected["layers"][1]["transform"] = json!({
        "offset":[0.125,-0.125],"scale":[0.75,1.25],"rotation_deg":90.0,
        "mirror_u":false,"mirror_v":true,"address":["repeat","outside_zero"]
    });
    assert_eq!(saved, expected);
    for name in ["right-mask.png", "right-dye.png", "right-craft.png"] {
        assert_eq!(fs::read(base.join(name)).unwrap(), fs::read(edited.join(name)).unwrap());
    }
    assert_ne!(fs::read(base.join("left-dye.png")).unwrap(), fs::read(edited.join("left-dye.png")).unwrap());
    assert_eq!(fs::read(edited.join(png_name)).unwrap(), png_bytes);
    assert_eq!(fs::read_to_string(edited.join(svg_name)).unwrap(), svg);

    let reopened = dir.join("reopened");
    ok(author(&edited.join("layers.json"), &[], &reopened));
    same_files(&edited, &reopened);
    let before_glbs = dir.join("before-glbs");
    let after_glbs = dir.join("after-glbs");
    ok(run_dye(&dir, &base.join("layers.json"), &before_glbs, &[]));
    ok(run_dye(&dir, &reopened.join("layers.json"), &after_glbs, &[]));
    for lod in 0..3 {
        let name = format!("stocking_lod{lod}.glb");
        let (before, after) = base_view_compare(&before_glbs.join(&name), &after_glbs.join(&name));
        assert_eq!(before.len(), 256 * 256 * 4);
        assert_eq!(after.len(), before.len());
        assert!(before.as_chunks::<4>().0.iter().zip(after.as_chunks::<4>().0).any(|(a, b)| a[..3] != b[..3]));
        assert!(before.as_chunks::<4>().0.iter().zip(after.as_chunks::<4>().0).all(|(a, b)| a[3] == b[3]));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn area_dye_composes_before_filtering_exact_phase_and_order() {
    let dir = root();
    let r = recipe(BuiltinMannequin::Cc0FemaleStandard);
    let cut = r.silhouette.coverage_bounds();
    inputs(&dir, r, Some(LegSide::Right));
    let doc = aligned_stack(&dir);
    let layer_path = dir.join("layers.json");
    let baseline = dir.join("base");
    ok(run(&dir, &baseline));
    let area_flag = ["--dye-filter", "area"];
    let export = |doc: &Value, name: &str, flag: &[&str]| {
        fs::write(&layer_path, doc.to_string()).unwrap();
        let output = dir.join(name);
        ok(run_dye(&dir, &layer_path, &output, flag));
        output
    };
    let antip = export(&doc,"antiphase",&area_flag);
    let center = export(&doc,"center",&[]);
    let mut align = doc.clone();
    align["layers"][1]["transform"]["mirror_u"] = json!(false);
    let aligned = export(&align,"aligned",&area_flag);
    align["layers"].as_array_mut().unwrap().reverse();
    let reversed = export(&align,"aligned-reversed",&area_flag);
    let receipt: Value = serde_json::from_slice(&fs::read(antip.join("single_leg_manifest.json")).unwrap()).unwrap();
    assert_eq!(receipt["dye_layers"]["dye_filter"]["common_cell_grid"], json!([512,256]));
    assert_eq!(receipt["dye_layers"]["dye_filter"]["cells_per_texel"], json!([2,1]));
    let legacy: Value = serde_json::from_slice(&fs::read(center.join("single_leg_manifest.json")).unwrap()).unwrap();
    assert!(legacy["dye_layers"].get("dye_filter").is_none());
    for lod in 0..3 {
        let name = format!("stocking_lod{lod}.glb");
        for (path, tint, coverage) in [
            // Independent 2-cell exact oracle: unlike averaging the masks
            // independently (would give 0.75), the antiphase pair is opaque dye.
            (&antip, [0.4375,0.375,0.4375], 1.0),
            (&aligned, [0.75,0.125,0.625], 0.5),
            (&reversed, [0.125,0.625,0.25], 0.5),
            (&center, [0.0;3], 0.0),
        ] {
            let (a,b) = base_view_compare(&baseline.join(&name), &path.join(&name));
            let mut count = 0;
            for (i,(old,new)) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).enumerate() {
                assert_eq!(old[3],new[3]);
                let garment_v = 1.0 - ((i/256) as f32+0.5)/256.0;
                if !(cut[0]..=cut[1]).contains(&garment_v) {
                    assert_eq!(old,new);
                    continue;
                }
                count += 1;
                if coverage == 0.0 {
                    assert_eq!(old,new,"center-only mask aliases to zero");
                    continue;
                }
                for c in 0..3 {
                    let expected = |code: f64| {
                        let yarn = lc((code / 255.0).clamp(0.0,1.0));
                        (255.0 * sc(yarn * (1.0-coverage) + tint[c] * coverage)).round()
                    };
                    let [lo,hi] = [-0.5,0.5].map(|d| expected(f64::from(old[c])+d));
                    assert!((lo..=hi).contains(&f64::from(new[c])), "{path:?} texel {i} channel {c}: {} not {lo}..={hi}", new[c]);
                }
            }
            assert!(count > 10_000);
        }
    }
    fs::remove_file(layer_path).unwrap();
    for entry in fs::read_dir(&dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().starts_with("png-mask-v1-") {
            fs::remove_file(entry.path()).unwrap();
        }
    }
    let repeat = dir.join("repeat");
    ok(run_dye(&antip,&antip.join("dye_layers.json"),&repeat,&area_flag));
    same_files(&antip,&repeat);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn area_dye_rejects_unproved_domains_and_work_before_output() {
    let dir = root();
    inputs(&dir,recipe(BuiltinMannequin::Cc0FemaleStandard),Some(LegSide::Right));
    let doc = aligned_stack(&dir);
    let layer_path = dir.join("layers.json");
    let output = dir.join("none");
    let refuses = |doc: &Value, options: &[&str], expected: &str| {
        fs::write(&layer_path, doc.to_string()).unwrap();
        let r = run_dye(&dir,&layer_path,&output,options);
        let stderr = String::from_utf8_lossy(&r.stderr);
        assert!(!r.status.success() && stderr.contains(expected), "{stderr}");
        assert!(!output.exists());
    };
    let flag = ["--dye-filter","area"];
    for (key,value) in [
        ("/layers/0/region",json!({"kind":"rect","min":[0.0,0.0],"max":[1.0,1.0]})),
        ("/layers/0/transform/offset",json!([0.0001,0])),
        ("/layers/0/transform/scale",json!([0.5,1])),
        ("/layers/0/transform/rotation_deg",json!(90)),
    ] {
        let mut bad = doc.clone();
        *bad.pointer_mut(key).unwrap() = value;
        refuses(&bad,&flag,"dye_layers_area_placement");
    }
    let mut coprime = doc.clone();
    coprime["assets"][0]["content_sha256"] = json!(gray_mask(&dir,[257,32],|_,_| 255));
    refuses(&coprime,&flag,"dye_layers_area_budget");
    let mut excess = doc.clone();
    excess["assets"][0]["content_sha256"] = json!(gray_mask(&dir,[2048,32],|_,_| 255));
    excess["assets"][1]["content_sha256"] = json!(gray_mask(&dir,[32,2048],|_,_| 255));
    refuses(&excess,&flag,"dye_layers_area_budget");
    refuses(&doc,&["--dye-filter","other"],"supports only area");
    refuses(&doc,&["--dye-filter","area","--dye-filter","area"],"duplicate single-leg option");
    let r = Command::new(env!("CARGO_BIN_EXE_reachin-cli")).args(["single-leg","--dye-filter","area"]).output().unwrap();
    assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains("--dye-filter requires --dye-layers"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sparse_chart_and_dye_share_the_actual_lod0_without_remapping_material_uv() {
    let work = root();
    for side in [LegSide::Left, LegSide::Right] {
        let dir = work.join(format!("{side:?}"));
        fs::create_dir(&dir).unwrap();
        let map = open_chart_inputs(&dir, side);
        let (_, layers, _) = fixture(&dir);
        let plain = dir.join("chart-only");
        let dyed = dir.join("dye-only");
        let joint = dir.join("joint");
        ok(run_chart(&dir, &plain));
        ok(run_dye(&dir, &layers, &dyed, &[]));
        let chart = dir.join("chart_map.json");
        let args = ["--chart-map", chart.to_str().unwrap()];
        ok(run_dye(&dir, &layers, &joint, &args));
        // The observational map must not modify any production texture, mesh
        // accessor or other GLB byte at any LOD.
        for lod in 0..3 {
            let name = format!("stocking_lod{lod}.glb");
            assert_eq!(fs::read(dyed.join(&name)).unwrap(), fs::read(joint.join(&name)).unwrap());
            base_view_compare(&plain.join(&name), &joint.join(&name));
        }
        let manifest:Value=serde_json::from_slice(&fs::read(joint.join("single_leg_manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["chart_reference"]["lod0_only"], true);
        assert_eq!(manifest["dye_layers"]["selected_side"],json!(side));
        assert_eq!(fs::read(joint.join("chart_map.json")).unwrap(), fs::read(&chart).unwrap());
        let a:Value=serde_json::from_slice(&fs::read(plain.join("chart_samples.json")).unwrap()).unwrap();
        let b:Value=serde_json::from_slice(&fs::read(joint.join("chart_samples.json")).unwrap()).unwrap();
        // Only the production GLB digest is allowed to differ in the chart
        // observation: it must identify the actual dyed asset.
        assert_ne!(a,b);
        let old_hash = file_digest(&fs::read(plain.join("stocking_lod0.glb")).unwrap());
        let new_hash = file_digest(&fs::read(joint.join("stocking_lod0.glb")).unwrap());
        assert_ne!(old_hash,new_hash);
        let old = serde_json::to_string(&a).unwrap();
        assert!(old.contains(&old_hash));
        assert_eq!(old.replace(&old_hash,&new_hash),serde_json::to_string(&b).unwrap());
        // Stale source binding or wrong side fails before publishing.
        let mut bad=map.clone();
        bad["body_topology_sha256"]=json!("0".repeat(64));
        fs::write(&chart,bad.to_string()).unwrap();
        let rejected=dir.join("rejected");
        let result=run_dye(&dir,&layers,&rejected,&args);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("source topology SHA256 mismatch"));
        assert!(!rejected.exists());
        bad=map;bad["piece_id"]=json!("wrong");
        fs::write(&chart,bad.to_string()).unwrap();
        let result=run_dye(&dir,&layers,&rejected,&args);
        assert!(!result.status.success());
        assert!(!rejected.exists());
    }
    fs::remove_dir_all(work).unwrap();
}

#[test]
fn mixed_svg_dye_matches_frozen_png_on_both_filters_and_replays() {
    let dir = root();
    inputs(&dir, recipe(BuiltinMannequin::Cc0FemaleStandard), Some(LegSide::Right));
    let (mut doc, layers, _) = fixture(&dir);
    doc["layers"][1]["region"] = json!({"kind":"full"});
    let xml = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
      <path d="M0 0 H32 V64 H0 Z" fill="#000000" fill-opacity="0.5"/>
    </svg>"##;
    let hash = file_digest(xml);
    let name = format!("svg-mask-v1-{hash}.svg");
    fs::write(dir.join(&name), xml).unwrap();
    let coverage: Vec<u8> = (0..4096).map(|i| if i%64 < 32 {128} else {0}).collect();
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 64, 64);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.write_header().unwrap().write_image_data(&coverage).unwrap();
    }
    let gray = file_digest(&png);
    fs::write(dir.join(format!("png-mask-v1-{gray}.png")), png).unwrap();
    let mut vector = doc.clone();
    vector["assets"][1]["kind"] = json!("svg_mask");
    vector["assets"][1]["encoding"] = json!("linear_coverage");
    vector["assets"][1]["content_sha256"] = json!(hash);
    doc["assets"][1]["encoding"] = json!("linear_gray");
    doc["assets"][1]["content_sha256"] = json!(gray);
    let oracle = dir.join("oracle.json");
    fs::write(&oracle, doc.to_string()).unwrap();
    fs::write(&layers, vector.to_string()).unwrap();
    for (label, args) in [("center", &[][..]), ("area", &["--dye-filter", "area"][..])] {
        let out = dir.join(label);
        let expected = dir.join(format!("{label}-png"));
        ok(run_dye(&dir, &layers, &out, args));
        ok(run_dye(&dir, &oracle, &expected, args));
        let manifest: Value = serde_json::from_slice(&fs::read(out.join("single_leg_manifest.json")).unwrap()).unwrap();
        let resources = &manifest["dye_layers"]["resources"];
        assert_eq!(resources[1], json!({
            "file":name, "sha256":hash, "rasterizer":"svg-mask-v1",
            "encoding":"linear_coverage", "coverage_grid":[64,64],
            "coverage_u8_sha256":file_digest(&coverage)
        }));
        assert_eq!(fs::read(out.join(&name)).unwrap(), xml);
        for lod in 0..3 {
            let glb = format!("stocking_lod{lod}.glb");
            assert!(fs::read(out.join(&glb)).unwrap() == fs::read(expected.join(glb)).unwrap());
        }
        let replay = dir.join(format!("{label}-replay"));
        ok(run_dye(&out, &out.join("dye_layers.json"), &replay, args));
        same_files(&out, &replay);
    }
    let bad = dir.join("rejected");
    fs::write(dir.join(&name), b"changed").unwrap();
    let result = run_dye(&dir, &layers, &bad, &[]);
    assert!(!result.status.success() && !bad.exists());
    assert!(String::from_utf8_lossy(&result.stderr).contains("SVG SHA-256 mismatch"));
    fs::remove_dir_all(dir).unwrap();
}
