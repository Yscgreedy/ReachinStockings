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
    let (mut a, ab) = glb_read(old);
    let (mut b, bb) = glb_read(dyed);
    let tex = uint(&a["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["index"]);
    let img = uint(&a["textures"][tex]["source"]);
    let target = uint(&a["images"][img]["bufferView"]);
    let mut pngs = None;
    for (i, ((x, n),(y, m))) in view_ranges(&a).into_iter().zip(view_ranges(&b)).enumerate() {
        if i == target {
            pngs = Some((png_rgba(&ab[x..x+n]), png_rgba(&bb[y..y+m])));
        } else {
            assert!(ab[x..x+n] == bb[y..y+m], "non-BaseColor view {i} changed");
        }
    }
    // Offsets after a differently compressed BaseColor container can change;
    // every other accessor, link, material and image payload must be invariant.
    for doc in [&mut a, &mut b] {
        for v in doc["bufferViews"].as_array_mut().unwrap() {
            v.as_object_mut().unwrap().remove("byteOffset");
        }
        doc["bufferViews"][target]["byteLength"] = json!(0);
        doc["buffers"][0]["byteLength"] = json!(0);
    }
    assert_eq!(a, b);
    let (old, new) = pngs.unwrap();
    let mut dyed_texels = 0;
    let mut saturated = 0;
    for (i,(old, new)) in old.chunks_exact(4).zip(new.chunks_exact(4)).enumerate() {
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
    fail("separate opt-in deliveries",&["--chart-map","no.json"]);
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
