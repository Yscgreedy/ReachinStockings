//! Discover exact witnesses from the entire Standard cut, then verify the
//! independent CLI archives, including prepared indices after tangent splits.
use reachin_core::{
    BuiltinMannequin, CutType, ExportFitBasis, Recipe,
    leg_override::{EditCommand, FieldEdit, LegOverrides, LegSide, SideState},
    product::ProductDocument, wardrobe::{Scope, Wardrobe},
};
use reachin_geometry::{FaceRetention, SourceFaceReference, generate_single_leg_assets_with_retained_reference};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::{Path, PathBuf}, process::Command};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        for i in 0u64.. {
            let p = std::env::temp_dir().join(format!("zone-bands-{}-{i}", std::process::id()));
            match fs::create_dir(&p) {
                Ok(()) => return Self(p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
        unreachable!()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn read(path: &Path, name: &str) -> Value {
    serde_json::from_slice(&fs::read(path.join(name)).unwrap()).unwrap()
}

fn run(root: &Path, out: &str, enabled: bool, rejection: Option<&str>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_reachin-cli"));
    cmd.current_dir(root).args(["single-leg", "--wardrobe", "wardrobe.json",
        "--overrides", "leg_overrides.json", "--chart-map", "chart.json",
        "--chart-retained-lods", "--out", out]);
    if enabled { cmd.args(["--zone-bands", "bands.json"]); }
    let result = cmd.output().unwrap();
    let msg = String::from_utf8_lossy(&result.stderr);
    if let Some(reason) = rejection {
        assert!(!result.status.success() && msg.contains(reason), "{reason}: {msg}");
        if out != "occupied" { assert!(!root.join(out).exists()); }
        println!("rejected {out}: {}", msg.trim());
    } else {
        assert!(result.status.success(), "{msg}");
    }
}

const UNIT: [[f64; 3]; 3] = [[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]];
fn authored(face: &SourceFaceReference) -> Value {
    let corners = [[10,10], [11,10], [10,11]].map(|[x,y]| json!({
        "needle":{"index":x,"fraction":0.25},"course":{"index":y,"fraction":0.25},"u_winding":0
    }));
    json!({"source_triangle":face.source_triangle,"source_vertices":face.source_vertices,"corners":corners})
}

fn inputs(root: &Path, map: &Value) -> Value {
    let bytes = serde_json::to_vec(map).unwrap();
    let spec = json!({"version":1,"chart_map_sha256":digest(&bytes),
        "nominal_cotton_tex":20.0,"diameter_mm":0.15,"bands":[
            {"craft":{"id":"low","revision":1},"start_course":9,"courses":4,
                "feather_courses":2.0,"roughness_factor":0.5},
            {"craft":{"id":"high","revision":1},"start_course":10,"courses":4,
                "feather_courses":2.0,"roughness_factor":0.25}
        ]});
    fs::write(root.join("chart.json"), bytes).unwrap();
    fs::write(root.join("bands.json"), serde_json::to_vec(&spec).unwrap()).unwrap();
    spec
}

fn uint(v: &Value) -> usize { v.as_u64().unwrap() as usize }
fn word(slice: &[u8]) -> usize { u32::from_le_bytes(slice[..4].try_into().unwrap()) as usize }
fn glb(bytes: &[u8]) -> (Value, &[u8]) {
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(word(&bytes[8..]), bytes.len());
    let end = 20 + word(&bytes[12..]);
    assert_eq!(&bytes[end+4..end+8], b"BIN\0");
    (serde_json::from_slice(&bytes[20..end]).unwrap(), &bytes[end..])
}

fn check_glb(out: &Path, lod: usize, painted: usize, corners: &Value, receipt: &Value, print: bool) {
    let file = format!("zone_lod{lod}.glb");
    let before = fs::read(out.join(format!("stocking_lod{lod}.glb"))).unwrap();
    let after = fs::read(out.join(&file)).unwrap();
    assert_eq!(receipt["outputs"][lod]["file"], file);
    assert_eq!(receipt["outputs"][lod]["sha256"], digest(&after));
    let (base, bin) = glb(&before);
    let (g, new_bin) = glb(&after);
    assert_eq!(bin, new_bin);
    assert_eq!(base["bufferViews"], g["bufferViews"]);
    let original = &base["meshes"][0]["primitives"][0];
    let index = uint(&original["indices"]);
    let acc = &base["accessors"][index];
    let count = uint(&acc["count"]) / 3;
    assert!(painted < count);
    let raw = 8 + uint(&base["bufferViews"][uint(&acc["bufferView"])]["byteOffset"]);
    for k in 0..3 {
        assert_eq!(word(&bin[raw + painted*12 + k*4..]), uint(&corners[k]["output_vertex"]));
    }
    let parts = g["meshes"][0]["primitives"].as_array().unwrap();
    let n = base["accessors"].as_array().unwrap().len();
    assert_eq!(g["accessors"].as_array().unwrap().len(), n + parts.len() - 1);
    assert_eq!(g["materials"].as_array().unwrap().len(), 2);
    assert_eq!(g["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"], 1.0);
    if print {
        // BIN includes every original PNG. Check the binding path too, so a
        // changed texture index cannot hide behind identical image bytes.
        for key in ["images", "textures", "samplers"] {
            assert_eq!(base[key], g[key]);
        }
        let mut expected = base["materials"][0].clone();
        let extras = expected.as_object_mut().unwrap().remove("extras").unwrap();
        let bindings = &extras["reachin_stockings"]["texture_bindings"];
        let mut images = vec![];
        for key in ["base_color", "optics"] {
            let texture = uint(&bindings[key]["texture"]);
            let image = uint(&base["textures"][texture]["source"]);
            assert_eq!(base["images"][image]["mimeType"], "image/png");
            let view = &g["bufferViews"][uint(&g["images"][image]["bufferView"])];
            let start = 8 + uint(&view["byteOffset"]);
            let end = start + uint(&view["byteLength"]);
            let field = if key == "base_color" { "base_color_png_sha256" } else { "optics_png_sha256" };
            assert_eq!(receipt[field], digest(&new_bin[start..end]));
            images.push(image);
        }
        assert_ne!(images[0], images[1]);
        assert_eq!(bindings["base_color"]["texture"], expected["pbrMetallicRoughness"]["baseColorTexture"]["index"]);
        assert_eq!(expected, g["materials"][0]);
        expected["name"] = json!("Zone_finish_1");
        expected["pbrMetallicRoughness"]["baseColorFactor"] = json!([1.0, 0.75, 0.5, 1.0]);
        assert_eq!(expected, g["materials"][1]);
    } else {
        assert_eq!(g["materials"][1]["pbrMetallicRoughness"]["roughnessFactor"], 0.53125);
    }
    let mut start = 0;
    for (run, part) in parts.iter().enumerate() {
        let id = if run == 0 { index } else { n + run - 1 };
        assert_eq!(uint(&part["indices"]), id);
        assert_eq!(part["attributes"], original["attributes"]);
        let slice = &g["accessors"][id];
        assert_eq!(slice["bufferView"], acc["bufferView"]);
        assert_eq!(slice["componentType"], 5125);
        assert_eq!(slice["type"], "SCALAR");
        assert_eq!(uint(&slice["byteOffset"]), start * 12);
        let len = uint(&slice["count"]);
        assert!(len > 0 && len.is_multiple_of(3));
        for i in start..start + len/3 {
            assert_eq!(uint(&part["material"]), usize::from(i == painted));
        }
        start += len/3;
    }
    assert_eq!(start, count);
    println!("LOD{lod} painted={painted} runs={} triangles={count} BIN={}", parts.len(), digest(bin));
}

fn standard() -> Recipe {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    r.silhouette.cut_type = CutType::OverKnee;
    r.silhouette.s_end = 0.48;
    r.silhouette.open_toe = true;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 64;
    r.export.optics_v1 = true;
    r.industrial.tension.as_mut().unwrap().contact = false;
    r
}

fn discover(r: &Recipe, side: LegSide) -> Option<([usize; 3], SourceFaceReference, SourceFaceReference, SourceFaceReference)> {
    let (_, _, faces, lods) = generate_single_leg_assets_with_retained_reference(r, side).unwrap();
    assert_eq!(faces.len(), lods.lod1.len());
    assert_eq!(faces.len(), lods.lod2.len());
    let mut exact = Vec::new();
    let mut lost = Vec::new();
    let mut clipped = Vec::new();
    for (i, f) in faces.iter().enumerate() {
        if f.barycentric != UNIT {
            clipped.push(*f);
        } else if let (FaceRetention::Retained { output_triangle: a },
                       FaceRetention::Retained { output_triangle: b }) = (lods.lod1[i], lods.lod2[i]) {
            exact.push(([i, a as usize, b as usize], *f));
        } else {
            lost.push(*f);
        }
    }
    println!("{side:?} total={} exact={} lost={} clipped={}", faces.len(), exact.len(), lost.len(), clipped.len());
    // Select only a fixture source with a changed destination ordinal.
    // The face is re-authored below on a tiny, synthetic local chart.
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../validation/chart-retained-lods-v1/interior-faces.json"
    )).unwrap();
    let label = if side == LegSide::Left { "left" } else { "right" };
    let (ids, kept) = *fixture[label].as_array()?.iter().find_map(|item| {
        exact.iter().find(|(ids, f)| {
            ids[0] != ids[1] && ids[0] != ids[2]
                && item["source_triangle"] == f.source_triangle
                && item["source_vertices"] == json!(f.source_vertices)
        })
    })?;
    let other = lost.into_iter().find(|f| f.source_vertices.iter().all(|v| !kept.source_vertices.contains(v)))?;
    println!("source={} indices={ids:?} lost={} clipped={}", kept.source_triangle, other.source_triangle, clipped.first()?.source_triangle);
    Some((ids, kept, other, *clipped.first()?))
}

fn setup(root: &Path) -> (Value, [usize; 3], SourceFaceReference, SourceFaceReference, SourceFaceReference) {
    let r = standard();
    let (side, (ids, kept, lost, clipped)) = [LegSide::Left, LegSide::Right].into_iter()
        .find_map(|side| discover(&r, side).map(|w| (side,w)))
        .expect("no exact uncut all-LOD witness and controls; do not substitute a neighbour");
    let inactive = if side == LegSide::Left { LegSide::Right } else { LegSide::Left };
    let product = ProductDocument::from_recipe("single-leg", r).unwrap();
    let wardrobe = Wardrobe::new(product, "single-leg/piece", Scope::Both).unwrap();
    let edits = LegOverrides::new(&wardrobe, "single-leg/piece").unwrap()
        .apply(&wardrobe, &EditCommand::Set { side: inactive,
            edit: FieldEdit::State { value: SideState::Disabled } }).unwrap();
    fs::write(root.join("wardrobe.json"), wardrobe.to_json_pretty().unwrap()).unwrap();
    fs::write(root.join("leg_overrides.json"), edits.to_json_pretty().unwrap()).unwrap();
    let t = wardrobe.context();
    let map = json!({"version":1,"piece_id":"single-leg/piece","product":t.product.key,
        "body_asset":t.body.key,"rest_pattern":t.rest_pattern.key,"side":side,
        "body_topology_sha256":"7d13cc5a1549a9c2c48c2515da9b50bf1f425ca513610c13816e2fece4ffe6d4",
        "chart":{"chart_id":"finish","mapping_version":1,"region":"ankle","course_end":"half_open",
            "start_mm":100.0,"length_mm":200.0,"circumference_mm":220.0,"needle_count":100,"course_count":100},
        "faces":[authored(&kept)]});
    (map, ids, kept, lost, clipped)
}

#[test]
fn exact_zone_bands_cli() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let (map, ids, kept, lost, clipped) = setup(root);
    inputs(root, &map);
    run(root, "off", false, None);
    run(root, "on", true, None);
    let off = root.join("off");
    let on = root.join("on");
    let manifest = "single_leg_manifest.json";
    let mut enabled = read(&on, manifest);
    assert!(enabled.as_object_mut().unwrap().remove("zone_bands").is_some());
    assert_eq!(enabled, read(&off, manifest));
    for entry in fs::read_dir(&off).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != manifest {
            assert!(!entry.file_name().to_string_lossy().starts_with("zone_"));
            assert!(fs::read(entry.path()).unwrap() == fs::read(on.join(entry.file_name())).unwrap());
        }
    }
    let receipt = read(&on, "zone_receipt.json");
    let input = fs::read(root.join("bands.json")).unwrap();
    assert_eq!(fs::read(on.join("zone_bands.json")).unwrap(), input);
    assert_eq!(receipt["input_sha256"], digest(&input));
    let face = &receipt["faces"][0];
    assert_eq!(face["source_triangle"], kept.source_triangle);
    assert_eq!(face["triangles"], json!(ids));
    // High takes .25 first, low takes .75 of the remaining .75.
    assert_eq!(face["weights"], json!([0.1875,0.5625,0.25]));
    assert_eq!(face["roughness_factor"], 0.53125);
    let samples = read(&off, "chart_samples.json");
    let retained = read(&off, "chart_retained_lods.json");
    let original = &samples["lods"][0]["triangles"][0];
    for (lod, id) in ids.into_iter().enumerate() {
        let record = if lod == 0 { original } else {
            let level = &retained["lods"][lod-1];
            assert_eq!(uint(&level["lod"]), lod);
            assert_eq!(level["faces"].as_array().unwrap().len(), 1);
            let f = &level["faces"][0];
            assert_eq!(f["status"], "retained");
            assert_eq!(uint(&f["lod0_triangle"]), ids[0]);
            for k in 0..3 {
                assert_eq!(f["corners"][k]["lod0_vertex"], original["corners"][k]["output_vertex"]);
                assert_eq!(f["corners"][k]["sample"], original["corners"][k]["sample"]);
            }
            f
        };
        assert_eq!(record["source_triangle"], kept.source_triangle);
        assert_eq!(record["source_vertices"], json!(kept.source_vertices));
        assert_eq!(uint(&record["output_triangle"]), id);
        for (k, unit) in UNIT.iter().enumerate() {
            assert_eq!(record["corners"][k]["barycentric"], json!(unit));
        }
        check_glb(&on, lod, id, &record["corners"], &receipt, false);
    }

    // The same source can be explicitly authored in the other supported
    // region. This fixture makes no claim about anatomical localization.
    let mut knee = map.clone();
    knee["chart"]["region"] = json!("knee");
    inputs(root, &knee);
    run(root, "knee", true, None);
    let knee_out = root.join("knee");
    let knee_report = read(&knee_out, "zone_receipt.json");
    let mut expected = receipt["faces"].clone();
    assert_eq!(expected[0]["address"]["chart"]["region"], "ankle");
    expected[0]["address"]["chart"]["region"] = json!("knee");
    assert_eq!(knee_report["faces"], expected);
    for lod in 0..3 {
        let name = format!("zone_lod{lod}.glb");
        assert!(fs::read(knee_out.join(&name)).unwrap() == fs::read(on.join(&name)).unwrap());
    }
    for (field, value, reason) in [
        ("region", json!("calf"), "only knee or ankle"),
        ("course_end", json!("closed"), "boundaries"),
        ("mapping_version", json!(2), "boundaries"),
        ("course_count", json!(10001), "budget"),
    ] {
        let mut invalid = map.clone();
        invalid["chart"][field] = value;
        inputs(root, &invalid);
        run(root, field, true, Some(reason));
    }
    let mut winding = map.clone();
    for corner in winding["faces"][0]["corners"].as_array_mut().unwrap() {
        corner["u_winding"] = json!(1);
    }
    inputs(root, &winding);
    run(root, "winding", true, Some("rejects winding"));
    let mut overflow = inputs(root, &map);
    overflow["bands"][0]["start_course"] = json!(99);
    fs::write(root.join("bands.json"), serde_json::to_vec(&overflow).unwrap()).unwrap();
    run(root, "overflow", true, Some("invalid zone band"));
    let mut missed = inputs(root, &map);
    for band in missed["bands"].as_array_mut().unwrap() { band["start_course"] = json!(50); }
    fs::write(root.join("bands.json"), serde_json::to_vec(&missed).unwrap()).unwrap();
    run(root, "missed", true, Some("no effective retained coverage"));

    inputs(root, &map);
    fs::create_dir(root.join("occupied")).unwrap();
    fs::write(root.join("occupied/zone_lod0.glb"), b"keep").unwrap();
    run(root, "occupied", true, Some("already exists"));
    assert_eq!(fs::read(root.join("occupied/zone_lod0.glb")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(root.join("occupied")).unwrap().count(), 1);
    fs::write(root.join("bands.json"), vec![b' '; 65537]).unwrap();
    run(root, "size", true, Some("64 KiB"));
    let mut spec = inputs(root, &map);
    spec["chart_map_sha256"] = json!("0".repeat(64));
    fs::write(root.join("bands.json"), serde_json::to_vec(&spec).unwrap()).unwrap();
    run(root, "digest", true, Some("chart digest"));
    let mut stale = map.clone();
    stale["product"]["revision"] = json!(98765);
    inputs(root, &stale);
    run(root, "stale", true, Some("identity mismatch"));
    for (name, faces, reason) in [
        ("clipped", json!([authored(&clipped)]), "clipped faces"),
        ("lost", json!([authored(&lost)]), "not retained at every LOD"),
        ("overlap", json!([authored(&kept), authored(&lost)]), "overlap or touch"),
    ] {
        let mut invalid = map.clone();
        invalid["faces"] = faces;
        inputs(root, &invalid);
        run(root, name, true, Some(reason));
    }
}

#[test]
fn retained_face_print_cli() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let (map, ids, kept, lost, clipped) = setup(root);
    let write = |chart: &Value, prints: Value| {
        let bytes = serde_json::to_vec(chart).unwrap();
        let spec = json!({"version":2,"chart_map_sha256":digest(&bytes),"prints":prints});
        fs::write(root.join("chart.json"), bytes).unwrap();
        fs::write(root.join("bands.json"), serde_json::to_vec(&spec).unwrap()).unwrap();
    };
    let ink = |source: u32, enabled: bool, coverage: f64| json!({
        "source_triangle":source,"enabled":enabled,"dye_coverage":coverage,"linear_rgb":[1.0,0.5,0.0]
    });
    let source = kept.source_triangle;
    write(&map, json!([]));
    run(root, "plain", false, None);
    let plain = root.join("plain");
    let inventory = |dir: &Path| fs::read_dir(dir).unwrap().map(|item| {
        let item = item.unwrap();
        (item.file_name(), digest(&fs::read(item.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let baseline = inventory(&plain);
    for (name, prints) in [
        ("empty", json!([])),
        ("disabled", json!([ink(source, false, 1.)])),
        ("zero", json!([ink(source, true, 0.)])),
    ] {
        write(&map, prints);
        run(root, name, true, None);
        assert_eq!(baseline, inventory(&root.join(name)));
    }

    write(&map, json!([ink(source, true, 0.5)]));
    run(root, "print", true, None);
    let out = root.join("print");
    for (file, hash) in &baseline {
        if file.to_str().unwrap() != "single_leg_manifest.json" {
            assert_eq!(&digest(&fs::read(out.join(file)).unwrap()), hash);
        }
    }
    let mut manifest = read(&out, "single_leg_manifest.json");
    assert_eq!(manifest.as_object_mut().unwrap().remove("zone_bands").unwrap(),
        json!({"input":"zone_bands.json","receipt":"zone_receipt.json"}));
    assert_eq!(manifest, read(&plain, "single_leg_manifest.json"));
    let receipt = read(&out, "zone_receipt.json");
    assert_eq!(receipt["version"], 2);
    assert_eq!(fs::read(out.join("zone_bands.json")).unwrap(), fs::read(root.join("bands.json")).unwrap());
    for name in ["stocking_lod0.glb", "stocking_lod1.glb", "stocking_lod2.glb",
                 "chart_map.json", "chart_samples.json", "chart_retained_lods.json"] {
        assert_eq!(receipt["sources"][name], digest(&fs::read(out.join(name)).unwrap()));
    }
    assert_eq!(receipt["input_sha256"], digest(&fs::read(root.join("bands.json")).unwrap()));
    assert_eq!(receipt["chart_map_sha256"], digest(&fs::read(out.join("chart_map.json")).unwrap()));
    assert_eq!(receipt["faces"][0]["source_triangle"], source);
    assert_eq!(receipt["faces"][0]["source_vertices"], json!(kept.source_vertices));
    assert_eq!(receipt["faces"][0]["triangles"], json!(ids));
    assert_eq!(receipt["faces"][0]["base_color_factor"], json!([1.0,0.75,0.5,1.0]));
    let samples = read(&out, "chart_samples.json");
    let retained = read(&out, "chart_retained_lods.json");
    for (lod, id) in ids.into_iter().enumerate() {
        let record = if lod == 0 { &samples["lods"][0]["triangles"][0] } else {
            let face = &retained["lods"][lod-1]["faces"][0];
            assert_eq!(face["status"], "retained");
            assert_eq!(face["lod0_triangle"], ids[0]);
            face
        };
        assert_eq!(record["source_triangle"], source);
        assert_eq!(record["output_triangle"], id);
        check_glb(&out, lod, id, &record["corners"], &receipt, true);
    }

    for (name, prints, reason) in [
        ("over", json!([ink(source, true, 1.01)]), "dye coverage"),
        ("wrong", json!([ink(lost.source_triangle, true, 1.)]), "not authored"),
        ("stack", json!([ink(source, true, 0.7),ink(source, true, 0.7)]), "at most one"),
    ] {
        write(&map, prints);
        run(root, name, true, Some(reason));
    }
    for (name, face, reason) in [
        ("lost", lost, "not retained at every LOD"),
        ("clipped", clipped, "clipped faces"),
    ] {
        let mut invalid = map.clone();
        invalid["faces"] = json!([authored(&face)]);
        write(&invalid, json!([ink(face.source_triangle, true, 1.)]));
        run(root, name, true, Some(reason));
    }
    let mut invalid_rgb = ink(source, true, 1.);
    invalid_rgb["linear_rgb"][1] = json!(-0.01);
    write(&map, json!([invalid_rgb]));
    run(root, "rgb", true, Some("linear RGB"));
    let mut stale = map.clone();
    stale["rest_pattern"]["revision"] = json!(98765);
    write(&stale, json!([ink(source, true, 1.)]));
    run(root, "wrong-rest", true, Some("identity mismatch"));
    let mut wrong_side = map.clone();
    wrong_side["side"] = if map["side"] == "left" { json!("right") } else { json!("left") };
    write(&wrong_side, json!([ink(source, true, 1.)]));
    run(root, "wrong-side", true, Some("identity mismatch"));
    let mut outside = map;
    outside["faces"][0]["source_triangle"] = json!(7796);
    write(&outside, json!([ink(7796, true, 1.)]));
    run(root, "outside", true, Some("source triangle 7796 ordered topology mismatch"));
}
