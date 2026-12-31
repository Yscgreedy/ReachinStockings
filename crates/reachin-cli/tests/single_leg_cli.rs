use std::{fs, path::Path, process::Command, time::{SystemTime, UNIX_EPOCH}};
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, PatternType, PosePreset, Recipe,
    leg_override::{Donor, EditCommand, Field, FieldEdit, LegOutcome, LegOverrides, LegSide,
        LengthSpec, PatternSpec, PatternU, SideState, ToeSpec}, product::ProductDocument,
    wardrobe::{Scope, Wardrobe}};
use serde_json::Value;

fn root() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("reachin-single-leg-{}-{id}-{sequence}", std::process::id()));
    fs::create_dir(&path).unwrap();
    path
}

fn recipe(mannequin: BuiltinMannequin) -> Recipe {
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = mannequin;
    recipe.silhouette.cut_type = CutType::OverKnee;
    recipe.silhouette.s_end = 0.62;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    // Exercise contact-envelope delivery in one actual case, without treating
    // normal lift as anatomical clearance or pressure.
    if let Some(tension) = &mut recipe.industrial.tension {
        tension.contact = mannequin == BuiltinMannequin::Cc0FemaleStandard;
    }
    recipe
}

fn input_documents(recipe: Recipe, inactive: Option<LegSide>) -> (Wardrobe, LegOverrides) {
    let template = ProductDocument::from_recipe("single-leg", recipe).unwrap();
    let wardrobe = Wardrobe::new(template, "single-leg/piece", Scope::Both).unwrap();
    let mut edits = LegOverrides::new(&wardrobe, "single-leg/piece").unwrap();
    if let Some(side) = inactive {
        edits = edits.apply(&wardrobe, &EditCommand::Set { side,
            edit: FieldEdit::State { value: SideState::Disabled } }).unwrap();
    }
    (wardrobe, edits)
}
fn write_inputs(path: &Path, wardrobe: &Wardrobe, edits: &LegOverrides) {
    fs::write(path.join("wardrobe.json"), wardrobe.to_json_pretty().unwrap()).unwrap();
    fs::write(path.join("leg_overrides.json"), edits.to_json_pretty().unwrap()).unwrap();
}
fn inputs(path: &Path, recipe: Recipe, inactive: Option<LegSide>) {
    let (wardrobe, edits) = input_documents(recipe, inactive);
    write_inputs(path, &wardrobe, &edits);
}
fn edit(wardrobe: &Wardrobe, edits: &LegOverrides, side: LegSide, edit: FieldEdit) -> LegOverrides {
    edits.apply(wardrobe, &EditCommand::Set { side, edit }).unwrap()
}

fn run(path: &Path, output: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("single-leg").arg("--wardrobe").arg(path.join("wardrobe.json"))
        .arg("--overrides").arg(path.join("leg_overrides.json"))
        .arg("--out").arg(output).output().unwrap()
}
fn uint(v: &Value) -> usize { v.as_u64().unwrap() as usize }
fn u32le(b: &[u8]) -> usize { u32::from_le_bytes(b.try_into().unwrap()) as usize }
fn accessor<'a>(doc: &Value, bin: &'a [u8], index: &Value, width: usize, component: u64) -> (&'a [u8], usize) {
    let a = &doc["accessors"][uint(index)];
    assert_eq!(a["componentType"].as_u64(), Some(component));
    let view = &doc["bufferViews"][uint(&a["bufferView"])];
    assert!(view.get("byteStride").is_none());
    let start = uint(&view["byteOffset"]) + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = uint(&a["count"]);
    (&bin[start..start + width * count], count)
}
fn glb_read(path: &Path) -> (Value, Vec<u8>) {
    let glb = fs::read(path).unwrap();
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(u32le(&glb[8..12]), glb.len());
    let json_len = u32le(&glb[12..16]);
    assert_eq!(&glb[16..20], b"JSON");
    let doc: Value = serde_json::from_slice(&glb[20..20+json_len]).unwrap();
    let bstart = 20 + json_len;
    assert_eq!(&glb[bstart+4..bstart+8], b"BIN\0");
    let bin = &glb[bstart+8..];
    assert_eq!(u32le(&glb[bstart..bstart+4]), bin.len());
    (doc, bin.to_vec())
}
fn glb_check(path: &Path, side: LegSide, expected_lod: usize, lod: &Value) {
    let (doc, bin) = glb_read(path);
    let bin = bin.as_slice();
    assert_eq!(doc["meshes"].as_array().unwrap().len(),1);
    assert_eq!(doc["skins"].as_array().unwrap().len(),1);
    let mesh = &doc["meshes"][0];
    let identity = &mesh["extras"]["reachin_single_leg_v1"];
    assert_eq!(identity["side"], serde_json::to_value(side).unwrap());
    assert_eq!(identity["piece_id"], "single-leg/piece");
    assert_eq!(uint(&identity["lod"]), expected_lod);
    assert_eq!(mesh["primitives"].as_array().unwrap().len(),1);
    let primitive = &mesh["primitives"][0];
    let a = &primitive["attributes"];
    let (positions, count) = accessor(&doc,bin,&a["POSITION"],12,5126);
    let (joints,jcount) = accessor(&doc,bin,&a["JOINTS_0"],8,5123);
    let (weights,wcount) = accessor(&doc,bin,&a["WEIGHTS_0"],16,5126);
    assert_eq!(count,jcount); assert_eq!(count,wcount);
    assert_eq!(count,uint(&lod["export_vertices"]));
    assert!(count>0);
    let (normals,ncount) = accessor(&doc,bin,&a["NORMAL"],12,5126);
    let (tangents,tcount) = accessor(&doc,bin,&a["TANGENT"],16,5126);
    let (uv,uvcount) = accessor(&doc,bin,&a["TEXCOORD_0"],8,5126);
    assert_eq!((ncount,tcount,uvcount),(count,count,count));
    for bytes in [positions,normals,tangents,uv,weights] {
        assert!(bytes.as_chunks::<4>().0.iter().all(|v| f32::from_le_bytes(*v).is_finite()));
    }
    for (j,w) in joints.as_chunks::<8>().0.iter().zip(weights.as_chunks::<16>().0) {
        let mut active = false;
        let mut sum = 0f32;
        for k in 0..4 {
            let joint = u16::from_le_bytes(j[2*k..2*k+2].try_into().unwrap());
            let weight = f32::from_le_bytes(w[4*k..4*k+4].try_into().unwrap());
            assert!(weight >= 0.0);
            sum += weight;
            if weight > 0.0 {
                let own = match side { LegSide::Left => (2..=7).contains(&joint), LegSide::Right => (8..=13).contains(&joint) };
                assert!(own || joint <= 1, "positive wrong-side influence {joint} {weight}");
                active |= own;
            }
        }
        assert!(active && (sum-1.0).abs()<1e-4);
    }
    let (indices,n) = accessor(&doc,bin,&primitive["indices"],4,5125);
    assert_eq!(n/3,uint(&lod["export_triangles"]));
    assert!(n>0 && n%3==0 && indices.as_chunks::<4>().0.iter().all(|i| u32le(i)<count));
}

#[test]
fn four_actual_native_exports_keep_source_side_and_closed_toe_at_every_lod() {
    let root = root();
    for mannequin in [BuiltinMannequin::Cc0FemaleStandard, BuiltinMannequin::Cc0FemaleAthletic] {
        let mut original_ids = Vec::new();
        let mut full_counts = Vec::new();
        for (side, inactive) in [(LegSide::Left,LegSide::Right),(LegSide::Right,LegSide::Left)] {
            inputs(&root,recipe(mannequin),Some(inactive));
            let out=root.join(format!("{}-{side:?}",mannequin.id()));
            let result=run(&root,&out);
            assert!(result.status.success(),"{mannequin:?} {side:?}: {}",String::from_utf8_lossy(&result.stderr));
            let manifest:Value=serde_json::from_slice(&fs::read(out.join("single_leg_manifest.json")).unwrap()).unwrap();
            assert_eq!(manifest["side"],serde_json::to_value(side).unwrap());
            assert_eq!(manifest["source_domain"]["side"],manifest["side"]);
            assert_eq!(manifest["closed_toe"],true);
            assert!(uint(&manifest["source_domain"]["toe_ridge_vertices"])>=2);
            assert!(uint(&manifest["source_domain"]["toe_cap_vertices"])>0);
            let ids:std::collections::HashSet<_>=manifest["source_domain"]["body_triangle_ids"].as_array().unwrap().iter().map(uint).collect();
            assert!(!ids.is_empty());
            let body=&manifest["body_preview"];
            assert_eq!(body["full_reference"],true);
            let preview=fs::read_to_string(out.join("body_preview.obj")).unwrap();
            assert_eq!(preview.lines().filter(|s|s.starts_with("v ")).count(),uint(&body["vertices"]));
            assert_eq!(preview.lines().filter(|s|s.starts_with("f ")).count(),uint(&body["triangles"]));
            assert!(ids.iter().all(|&id|id<uint(&body["triangles"])));
            full_counts.push((uint(&body["vertices"]),uint(&body["triangles"])));
            original_ids.push(ids);
            let lods=manifest["lods"].as_array().unwrap();
            assert_eq!(lods.len(),3);
            for (i,lod) in lods.iter().enumerate() {
                assert_eq!(lod["topology"]["matches_style"],true);
                assert_eq!(lod["topology"]["actual_pieces"],1);
                assert_eq!(lod["topology"]["pieces"][0]["upper_loops"],1);
                assert_eq!(lod["topology"]["pieces"][0]["lower_loops"],0);
                glb_check(&out.join(lod["file"].as_str().unwrap()),side,i,lod);
            }
            assert!(uint(&lods[1]["source_triangles"]) <= uint(&lods[0]["source_triangles"]));
            assert!(uint(&lods[2]["source_triangles"]) <= uint(&lods[1]["source_triangles"]));
            if mannequin == BuiltinMannequin::Cc0FemaleStandard {
                let contact = &manifest["contact_envelope"];
                assert_eq!(uint(&contact["vertices"]),uint(&lods[0]["source_vertices"]));
                let lift = contact["max_lift_m"].as_f64().unwrap();
                assert!((0.0..=0.012000001).contains(&lift));
            } else { assert!(manifest["contact_envelope"].is_null()); }
            // One real save/reopen run exercises the exact delivery contract.
            // Avoid duplicating all four expensive exports on every CI job.
            if mannequin == BuiltinMannequin::Cc0FemaleAthletic && side == LegSide::Left {
                let again=out.join("replay");
                assert!(run(&out,&again).status.success());
                for lod in lods { let name=lod["file"].as_str().unwrap();
                    assert_eq!(fs::read(out.join(name)).unwrap(),fs::read(again.join(name)).unwrap()); }
            }
        }
        assert_eq!(full_counts[0],full_counts[1]);
        assert!(original_ids[0].is_disjoint(&original_ids[1]));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unsupported_shared_or_pose_or_multiple_active_legs_fail_before_writes() {
    let root=root();
    let standard=BuiltinMannequin::Cc0FemaleStandard;
    let mut crossed=recipe(standard); crossed.pose.preset=PosePreset::SeatedCrossed;
    let mut shared=recipe(standard); shared.silhouette.cut_type=CutType::Pantyhose; shared.silhouette.s_end=0.90;
    let mut high=recipe(standard); high.silhouette.s_end=0.90;
    let mut preview=recipe(standard); preview.export.fit_basis=ExportFitBasis::PreviewShape;
    let generic=recipe(BuiltinMannequin::Cc0FemaleGeneric);
    let mut external=recipe(standard); external.body_mesh_path=Some("not-opened.obj".into());
    let mut accessory=recipe(standard); accessory.accessories=reachin_core::find_accessory_kit("french_garter").unwrap().accessories;
    for (config,inactive,reason) in [
        (external,Some(LegSide::Right),"bundled neutral reference"),
        (accessory,Some(LegSide::Right),"without accessories"),
        (generic,Some(LegSide::Right),"bundled neutral reference"),
        (crossed,Some(LegSide::Right),"bundled neutral reference"),
        (shared,Some(LegSide::Right),"SharedWaist"),
        (high,Some(LegSide::Right),"intersects single-leg coverage"),
        (preview,Some(LegSide::Right),"bundled neutral reference"),
        (recipe(standard),None,"two active legs"),
    ] {
        inputs(&root,config,inactive);
        let out=root.join("must-not-exist");
        let result=run(&root,&out); assert!(!result.status.success()); assert!(!out.exists());
        assert!(String::from_utf8_lossy(&result.stderr).contains(reason),"{}",String::from_utf8_lossy(&result.stderr));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn explicit_shorter_open_toe_and_motif_override_reach_the_actual_glb() {
    let root = root();
    let side = LegSide::Left;
    let mut base = recipe(BuiltinMannequin::Cc0FemaleStandard);
    // The nominal base product has no green pigment or motif.
    base.textile.base_color = [0.02; 3];
    base.textile.top_color = None;
    base.textile.pattern = PatternType::None;
    base.textile.pattern_color = None;
    base.industrial.tension.as_mut().unwrap().contact = false;
    let (wardrobe, edits) = input_documents(base, Some(LegSide::Right));
    let edits = edit(&wardrobe, &edits, side, FieldEdit::Length { value: Field::Override {
        value: LengthSpec { cut: CutType::KneeHigh, s_start: 0.0, s_end: 0.48, rest_length_mm: 420.0 },
    }});
    let edits = edit(&wardrobe, &edits, side, FieldEdit::Toe { value: Field::Override {
        value: ToeSpec { open: true, reinforced: false },
    }});
    let edits = edit(&wardrobe, &edits, side, FieldEdit::Pattern { value: Field::Override {
        value: PatternSpec { motif: PatternType::PolkaDot, scale: 1.0, opacity: 1.0,
            color: Some([0.0, 1.0, 0.0]), u: PatternU::Native },
    }});
    write_inputs(&root, &wardrobe, &edits);
    let out = root.join("override");
    let result = run(&root, &out);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let manifest: Value = serde_json::from_slice(&fs::read(out.join("single_leg_manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["side"], "left");
    assert_eq!(manifest["closed_toe"], false);
    assert_eq!(manifest["effective_fields"]["relaxed_length_mm"], 420.0);
    assert_eq!(manifest["effective_fields"]["pattern"]["motif"], serde_json::to_value(PatternType::PolkaDot).unwrap());
    assert_eq!(manifest["source_domain"]["toe_ridge_vertices"], 0);
    assert_eq!(manifest["source_domain"]["toe_cap_vertices"], 0);
    for (i, lod) in manifest["lods"].as_array().unwrap().iter().enumerate() {
        let path = out.join(lod["file"].as_str().unwrap());
        glb_check(&path, side, i, lod);
        assert_eq!(lod["topology"]["matches_style"], true);
        assert_eq!(lod["topology"]["pieces"][0]["upper_loops"], 1);
        assert_eq!(lod["topology"]["pieces"][0]["lower_loops"], 1);
        let (doc, bin) = glb_read(&path);
        let primitive = &doc["meshes"][0]["primitives"][0];
        let (uv, _) = accessor(&doc, &bin, &primitive["attributes"]["TEXCOORD_0"], 8, 5126);
        // GLB stores 1-s, so actual UV bounds witness the selected cut.
        let longitudinal = uv.as_chunks::<8>().0.iter().map(|uv| 1.0-f32::from_le_bytes(uv[4..8].try_into().unwrap()));
        let (lo, hi) = longitudinal.fold((f32::INFINITY,f32::NEG_INFINITY), |(lo,hi),s| (lo.min(s),hi.max(s)));
        assert!((lo-0.065).abs()<1e-5 && (hi-0.48).abs()<1e-5, "{lo}..{hi}");
        let material=&doc["materials"][uint(&primitive["material"])];
        assert_eq!(material["extras"]["reachin_stockings"]["industrial"]["relaxed_length_mm"], 420.0);
        let texture=&doc["textures"][uint(&material["pbrMetallicRoughness"]["baseColorTexture"]["index"])];
        let image=&doc["images"][uint(&texture["source"])];
        let view=&doc["bufferViews"][uint(&image["bufferView"])];
        let start=uint(&view["byteOffset"]);
        let length=uint(&view["byteLength"]);
        let decoder=png::Decoder::new(&bin[start..start+length]);
        let mut reader=decoder.read_info().unwrap();
        let mut pixels=vec![0;reader.output_buffer_size()];
        let info=reader.next_frame(&mut pixels).unwrap();
        assert_eq!(info.color_type,png::ColorType::Rgba);
        assert_eq!(info.bit_depth,png::BitDepth::Eight);
        let mut green=0;
        let mut not_green=0;
        for (y,row) in pixels[..info.buffer_size()].chunks_exact(info.width as usize*4).enumerate() {
            let s=1.0-(y as f32+0.5)/info.height as f32;
            if s<=0.08 || s>=0.40 { continue; }
            for p in row.as_chunks::<4>().0.iter().filter(|p|p[3]>0) {
                if p[..3]==[0,255,0] { green+=1; }
                else { not_green+=1; }
            }
        }
        assert!(green>0 && not_green>0,"missing actual patterned green and background pixels in coverage");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unsupported_donors_or_pattern_orientation_and_occupied_destinations_are_unchanged() {
    let root=root();
    let base=recipe(BuiltinMannequin::Cc0FemaleStandard);
    let (mut wardrobe, edits)=input_documents(base.clone(),Some(LegSide::Right));
    let side=LegSide::Left;
    let mirror=edit(&wardrobe,&edits,side,FieldEdit::Pattern { value:Field::Override { value:PatternSpec {
        motif:PatternType::PolkaDot,scale:1.0,opacity:1.0,color:None,u:PatternU::ReflectU,
    } } });
    let reject = |wardrobe: &Wardrobe, edits: &LegOverrides, why: &str| {
        write_inputs(&root,wardrobe,edits);
        let out=root.join("no-output");
        let result=run(&root,&out);
        assert!(!result.status.success() && !out.exists());
        assert!(String::from_utf8_lossy(&result.stderr).contains(why),"{}",String::from_utf8_lossy(&result.stderr));
    };
    reject(&wardrobe,&mirror,"reflected pattern");
    let donor=ProductDocument::from_recipe("different-product",base).unwrap();
    let donor_key=donor.product.key.clone();
    wardrobe.add(donor,"hidden-donor",Scope::Both).unwrap();
    wardrobe.set_visible("hidden-donor",false).unwrap();
    let cross=edit(&wardrobe,&edits,side,FieldEdit::Material { value:Field::Override { value:Donor { product:donor_key } } });
    assert!(cross.resolve(&wardrobe).unwrap().iter().any(|leg|leg.side==side && matches!(&leg.outcome,LegOutcome::Active { .. })));
    reject(&wardrobe,&cross,"cross-product material/knit donors");
    write_inputs(&root,&wardrobe,&edits);
    let dir=root.join("existing-dir"); fs::create_dir(&dir).unwrap();
    let file=root.join("existing-file"); fs::write(&file,b"preserve").unwrap();
    fs::write(dir.join("sentinel"),b"keep directory").unwrap();
    let occupied = |path: &Path| {
        let result=run(&root,path);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("already exists"));
    };
    occupied(&dir); occupied(&file);
    #[cfg(unix)] {
        use std::os::unix::fs::symlink;
        let link=root.join("link"); symlink(&dir,&link).unwrap();
        let missing=root.join("missing-target");
        let dangling=root.join("dangling"); symlink(&missing,&dangling).unwrap();
        occupied(&link); occupied(&dangling);
        assert_eq!(fs::read_link(&link).unwrap(),dir);
        assert_eq!(fs::read_link(&dangling).unwrap(),missing);
        assert!(!missing.exists());
    }
    assert_eq!(fs::read(&file).unwrap().as_slice(),b"preserve");
    assert_eq!(fs::read(dir.join("sentinel")).unwrap().as_slice(),b"keep directory");
    assert_eq!(fs::read_dir(&dir).unwrap().count(),1);
    fs::remove_dir_all(root).unwrap();
}

const STANDARD_BODY_TOPOLOGY:&str="7d13cc5a1549a9c2c48c2515da9b50bf1f425ca513610c13816e2fece4ffe6d4";

fn run_chart(path:&Path,out:&Path)->std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("single-leg").arg("--wardrobe").arg(path.join("wardrobe.json"))
        .arg("--overrides").arg(path.join("leg_overrides.json"))
        .arg("--chart-map").arg(path.join("chart_map.json")).arg("--out").arg(out).output().unwrap()
}
// Explicit authored near-seam crossing: adjacent source faces share a clipped
// original body edge. The address assignment is synthetic, not anatomically inferred.
fn chart_fixture(side:LegSide,wardrobe:&Wardrobe)->Value {
    use serde_json::json;
    let (faces,edge)=match side {
        LegSide::Left=> ([(5124,[2687,2690,2691]),(5943,[2687,3351,2690])],[2687,2690]),
        LegSide::Right=> ([(1177,[757,758,759]),(1179,[760,759,758])],[758,759]),
    };
    let make=|needle:u32,fraction:f64,winding:i32,course:u32|json!({"needle":{"index":needle,"fraction":fraction},"course":{"index":course,"fraction":0.25},"u_winding":winding});
    let faces:Vec<_>=faces.into_iter().enumerate().map(|(i,(face,vertices))|{
        // Distinct third points on opposite sides of the shared lifted chart
        // edge. Right also shifts one whole face by +N to exercise legal lifts.
        let shift=if side==LegSide::Right && i==1 {1}else{0};
        let corners=vertices.map(|id| if id==edge[0] {make(99,0.5,shift,10)}
            else if id==edge[1] {make(0,0.5,1+shift,12)}
            else if i==0 {make(99,0.75,shift,12)}
            else {make(0,0.75,1+shift,10)});
        json!({"source_triangle":face,"source_vertices":vertices,"corners":corners})
    }).collect();
    let template=wardrobe.context();
    json!({"version":1,"piece_id":"single-leg/piece","product":template.product.key,"body_asset":template.body.key,
        "rest_pattern":template.rest_pattern.key,"side":side,"body_topology_sha256":STANDARD_BODY_TOPOLOGY,
        "chart":{"chart_id":"authored-ankle-seam","mapping_version":1,"region":"ankle","course_end":"half_open",
            "start_mm":100.0,"length_mm":200.0,"circumference_mm":220.0,"needle_count":100,"course_count":100},"faces":faces})
}
fn open_chart_inputs(path:&Path,side:LegSide)->Value {
    let mut r=recipe(BuiltinMannequin::Cc0FemaleStandard);
    r.silhouette.open_toe=true; r.silhouette.s_end=0.48;
    r.industrial.tension.as_mut().unwrap().contact=false;
    let inactive=if side==LegSide::Left{LegSide::Right}else{LegSide::Left};
    let (wardrobe,edits)=input_documents(r,Some(inactive));
    write_inputs(path,&wardrobe,&edits);
    let map=chart_fixture(side,&wardrobe);
    let mut bytes=serde_json::to_vec_pretty(&map).unwrap();
    if side==LegSide::Right {
        // Exact input limit, with original trailing whitespace retained in the
        // archive. A pretty/compact reserialization could change replay bytes.
        bytes.resize(reachin_export::single_leg::MAX_CHART_MAP_BYTES,b' ');
    }
    fs::write(path.join("chart_map.json"),bytes).unwrap();
    map
}
fn sha_file(path:&Path)->String {
    use sha2::{Digest,Sha256};
    Sha256::digest(fs::read(path).unwrap()).iter().map(|b|format!("{b:02x}")).collect()
}
fn num(v:&Value)->f64{v.as_f64().unwrap()}
fn lifted(c:&Value)->[f64;2]{
    [num(&c["u_winding"])*100.0+num(&c["needle"]["index"])+num(&c["needle"]["fraction"]),
        num(&c["course"]["index"])+num(&c["course"]["fraction"])]
}
type PreviewSource = (Vec<[f64; 3]>, Vec<[f64; 3]>, Vec<[usize; 3]>);

fn preview_source(path: &Path) -> PreviewSource {
    let mut points=Vec::new(); let mut normals=Vec::new(); let mut faces=Vec::new();
    for line in fs::read_to_string(path).unwrap().lines() {
        let fields:Vec<_>=line.split_whitespace().collect();
        match fields.first().copied(){
            Some("v")=>points.push(std::array::from_fn(|i|fields[i+1].parse().unwrap())),
            Some("vn")=>normals.push(std::array::from_fn(|i|fields[i+1].parse().unwrap())),
            Some("f")=>{assert_eq!(fields.len(),4);faces.push(std::array::from_fn(|i|fields[i+1].split('/').next().unwrap().parse::<usize>().unwrap()-1));},
            _=>{},
        }
    }
    (points,normals,faces)
}

#[test]
fn actual_open_leg_chart_source_phase_corner_order_and_replay() {
    use sha2::{Digest,Sha256};
    let root=root();
    for side in [LegSide::Left,LegSide::Right] {
        let map=open_chart_inputs(&root,side);
        let out=root.join(format!("chart-{side:?}"));
        let result=run_chart(&root,&out);
        assert!(result.status.success(),"{side:?}: {}",String::from_utf8_lossy(&result.stderr));
        let sidecar:Value=serde_json::from_slice(&fs::read(out.join("chart_samples.json")).unwrap()).unwrap();
        let manifest:Value=serde_json::from_slice(&fs::read(out.join("single_leg_manifest.json")).unwrap()).unwrap();
        assert_eq!(sidecar["side"],serde_json::to_value(side).unwrap());
        assert_eq!(fs::read(root.join("chart_map.json")).unwrap(),fs::read(out.join("chart_map.json")).unwrap());
        for (field,file) in [("wardrobe_sha256","wardrobe.json"),("leg_overrides_sha256","leg_overrides.json"),("chart_map_sha256","chart_map.json")] {
            assert_eq!(sidecar[field],sha_file(&out.join(file)));
        }
        let lods=sidecar["lods"].as_array().unwrap();
        assert_eq!(lods.len(),3);
        let lod=&lods[0]; assert_eq!(lod["status"],"sparse_mapped");
        assert_eq!(lod["file"],"stocking_lod0.glb");
        assert_eq!(lod["glb_sha256"],sha_file(&out.join("stocking_lod0.glb")));
        for other in &lods[1..] {assert_eq!(other["status"],"unavailable_lod");assert_eq!(other["mapped_triangles"],0);assert!(other.get("triangles").is_none());}
        let glb=out.join("stocking_lod0.glb");
        glb_check(&glb,side,0,&manifest["lods"][0]);
        let (doc,bin)=glb_read(&glb);
        let primitive=&doc["meshes"][0]["primitives"][0];
        let (indices,count)=accessor(&doc,&bin,&primitive["indices"],4,5125);
        assert_eq!(uint(&lod["total_triangles"]),count/3);
        let (positions,_)=accessor(&doc,&bin,&primitive["attributes"]["POSITION"],12,5126);
        let (points,normals,source_faces)=preview_source(&out.join("body_preview.obj"));
        let mut hash=Sha256::new();hash.update(b"reachin-body-topology-v1\0");hash.update((points.len() as u64).to_le_bytes());hash.update((source_faces.len() as u64).to_le_bytes());
        for tri in &source_faces {for &v in tri {hash.update((v as u32).to_le_bytes());}}
        let body_digest:String=hash.finalize().iter().map(|b|format!("{b:02x}")).collect();
        assert_eq!(body_digest,STANDARD_BODY_TOPOLOGY);assert_eq!(sidecar["body_topology_sha256"],body_digest);
        let samples=lod["triangles"].as_array().unwrap();
        assert_eq!(samples.len(),uint(&lod["mapped_triangles"]));assert_eq!(samples.len()+uint(&lod["unprovided_triangles"]),count/3);
        let shared=match side{LegSide::Left=>[2687,2690],LegSide::Right=>[758,759]};
        let mut shared_samples=Vec::<(usize,[f64;2])>::new();
        let mut seen=std::collections::BTreeSet::new();
        let mut seen_source=std::collections::BTreeSet::new();
        let authored=map["faces"].as_array().unwrap();
        for tri in samples {
            let output_triangle=uint(&tri["output_triangle"]);
            assert!(seen.insert(output_triangle) && output_triangle<count/3);
            let source_triangle=uint(&tri["source_triangle"]);seen_source.insert(source_triangle);
            let source=&source_faces[source_triangle];
            let source_ids=std::array::from_fn::<_,3,_>(|k|uint(&tri["source_vertices"][k]));
            assert_eq!(*source,source_ids);
            let a=authored.iter().find(|a|uint(&a["source_triangle"])==source_triangle).unwrap();
            assert_eq!(a["source_vertices"],tri["source_vertices"]);
            let authored_uv=std::array::from_fn::<_,3,_>(|k|lifted(&a["corners"][k]));
            for (k,corner) in tri["corners"].as_array().unwrap().iter().enumerate(){
                let out_vertex=uint(&corner["output_vertex"]);
                assert_eq!(u32le(&indices[(output_triangle*3+k)*4..(output_triangle*3+k+1)*4]),out_vertex);
                let b=std::array::from_fn::<_,3,_>(|i|num(&corner["barycentric"][i]));
                assert!(b.iter().all(|x|*x>=0.0 && *x<=1.0)); assert!((b.iter().sum::<f64>()-1.0).abs()<1e-12);
                let expected=std::array::from_fn::<_,2,_>(|j| (0..3).map(|i|b[i]*authored_uv[i][j]).sum::<f64>());
                let sample=&corner["sample"];let reference=&sample["reference"];let address=&reference["address"];
                assert_eq!(address["chart"]["side"],sidecar["side"]);assert_eq!(address["rest_pattern"],sidecar["rest_pattern"]);
                let observed=[num(&reference["u_winding"])*100.0+num(&address["needle"]["index"])+num(&address["needle"]["fraction"]),num(&address["course"]["index"])+num(&address["course"]["fraction"])];
                for j in 0..2 {assert!((observed[j]-expected[j]).abs()<=1e-6,"phase {observed:?} vs {expected:?}");}
                let canonical=[expected[0].rem_euclid(100.0)/100.0,expected[1]/100.0];
                for j in 0..2 {assert!((num(&sample["canonical_uv"][j])-canonical[j]).abs()<1e-8);}
                // Source preview positions are rounded to 6 decimals, so use a
                // conservative micrometre bound for offset-and-cut interpolation.
                // These lower-cut faces are far from the upper welt, contact is off.
                let expected_pos=std::array::from_fn::<_,3,_>(|axis|(0..3).map(|i|{
                    let n=normals[source[i]];let len=n.iter().map(|x|x*x).sum::<f64>().sqrt();
                    b[i]*(points[source[i]][axis]+0.0014*n[axis]/len)
                }).sum::<f64>());
                let actual=std::array::from_fn::<_,3,_>(|j|f64::from(f32::from_le_bytes(positions[out_vertex*12+j*4..out_vertex*12+j*4+4].try_into().unwrap())));
                for j in 0..3 {assert!((actual[j]-expected_pos[j]).abs()<3e-6,"source barycentric position mismatch");}
                let nonzero:Vec<_>=(0..3).filter(|&i|b[i]>0.0).map(|i|source[i]).collect();
                if nonzero.len()==2 && shared.iter().all(|id|nonzero.contains(id)) {shared_samples.push((source_triangle,observed));}
            }
        }
        assert_eq!(seen_source.len(),2);
        let first=*shared_samples.first().expect("actual shared clipped edge");
        assert!(shared_samples.iter().any(|sample|sample.0!=first.0));
        for (source,sample) in shared_samples {
            let whole_turn=if source!=first.0 && side==LegSide::Right {100.0}else{0.0};
            assert!(((sample[0]-first.1[0]).abs()-whole_turn).abs()<=1e-6);
            assert!((sample[1]-first.1[1]).abs()<=1e-6);
            let circular=(sample[0]-first.1[0]).rem_euclid(100.0);
            assert!(circular.min(100.0-circular)<=1e-6);
        }
        if side==LegSide::Left {
            let legacy=root.join("no-observer"); assert!(run(&root,&legacy).status.success());
            assert!(!legacy.join("chart_samples.json").exists());
            let mut current=manifest.clone();current.as_object_mut().unwrap().remove("chart_reference");
            let unsupported=current["unsupported"].as_array_mut().unwrap();
            *unsupported.iter_mut().find(|v|v.as_str()==Some("full anatomical chart and higher LOD correspondence")).unwrap()=serde_json::json!("anatomical corner chart");
            let original:Value=serde_json::from_slice(&fs::read(legacy.join("single_leg_manifest.json")).unwrap()).unwrap();
            assert_eq!(current,original);
            for file in ["stocking_lod0.glb","stocking_lod1.glb","stocking_lod2.glb","body_preview.obj","wardrobe.json","leg_overrides.json"] {
                assert_eq!(fs::read(out.join(file)).unwrap(),fs::read(legacy.join(file)).unwrap());
            }
        }
        let again=root.join(format!("chart-replay-{side:?}"));
        let replay=run_chart(&out,&again);
        assert!(replay.status.success(),"{}",String::from_utf8_lossy(&replay.stderr));
        for file in ["stocking_lod0.glb","stocking_lod1.glb","stocking_lod2.glb","chart_samples.json","chart_map.json","single_leg_manifest.json"] {
            assert_eq!(fs::read(out.join(file)).unwrap(),fs::read(again.join(file)).unwrap());
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stale_wrong_or_missing_authored_chart_mapping_rejected_before_output() {
    use serde_json::json;
    let root=root();let map=open_chart_inputs(&root,LegSide::Left);
    let reject=|text:&str,reason:&str|{
        fs::write(root.join("chart_map.json"),text).unwrap();
        let out=root.join("must-not-exist");let r=run_chart(&root,&out);
        assert!(!r.status.success()&&!out.exists());assert!(String::from_utf8_lossy(&r.stderr).contains(reason),"{}",String::from_utf8_lossy(&r.stderr));
    };
    let mut wrong=map.clone();wrong["side"]=json!("right");reject(&wrong.to_string(),"identity mismatch");
    let mut stale=map.clone();stale["rest_pattern"]["revision"]=json!(2);reject(&stale.to_string(),"identity mismatch");
    let mut dup=map.clone();let f=dup["faces"][0].clone();dup["faces"].as_array_mut().unwrap().push(f);reject(&dup.to_string(),"duplicate authored source triangle");
    let mut missing=map.clone();missing["faces"][0]["corners"].as_array_mut().unwrap().pop();reject(&missing.to_string(),"three ordered entries");
    let mut stale=map.clone();stale["body_topology_sha256"]=json!("0".repeat(64));reject(&stale.to_string(),"source topology SHA256 mismatch");
    let mut wrong=map.clone();wrong["faces"][0]["source_vertices"].as_array_mut().unwrap().swap(0,1);
    wrong["faces"][0]["corners"].as_array_mut().unwrap().swap(0,1);
    reject(&wrong.to_string(),"ordered topology mismatch");
    let mut conflict=map.clone();conflict["faces"][1]["corners"][2]["course"]["index"]=json!(13);
    reject(&conflict.to_string(),"conflicting canonical stitch address");
    let mut winding=map.clone();winding["faces"][1]["corners"][0]["u_winding"]=json!(1);
    reject(&winding.to_string(),"conflicting shared-edge winding");
    let mut folded=map.clone();folded["faces"][1]["corners"][1]=map["faces"][0]["corners"][2].clone();
    reject(&folded.to_string(),"folded or nonmanifold adjacent chart orientation");
    let mut oversized=map.to_string();oversized.push_str(&" ".repeat(reachin_export::single_leg::MAX_CHART_MAP_BYTES+1-oversized.len()));
    reject(&oversized,"chart map exceeds input byte limit");
    // A valid original face from the bare right leg is not an authored mapping
    // on a left selected domain, even if all supplied chart IDs say left.
    let mut absent=map.clone();absent["faces"][0]["source_triangle"]=json!(1177);absent["faces"][0]["source_vertices"]=json!([757,758,759]);reject(&absent.to_string(),"missing from actual clipped source");
    let duplicate=map.to_string().replacen("\"version\":1","\"version\":1,\"version\":1",1);reject(&duplicate,"duplicate chart map key");
    fs::remove_dir_all(root).unwrap();
}

fn run_regional_fit(package:&Path,input:&Path,out:&Path)->std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("regional-fit").arg("--package").arg(package).arg("--input").arg(input).arg("--out").arg(out).output().unwrap()
}

#[test]
fn actual_generated_source_path_regional_fit_preserves_reference_and_material() {
    use reachin_core::{fabric::{Fabric,Source}, industrial::Covering, mass_ledger::{self,Area,AreaBasis,AreaUnit,CountBasis,FeedInput,Length,LengthBasis,LengthUnit,Losses,MassBoundary,Ratio,StrandInput}};
    use serde_json::json;
    let root=root();
    let mut r=recipe(BuiltinMannequin::Cc0FemaleStandard);
    r.silhouette.open_toe=true;r.silhouette.s_start=0.065;r.silhouette.s_end=0.48;
    r.industrial.tension.as_mut().unwrap().contact=false;
    let (wardrobe,edits)=input_documents(r,Some(LegSide::Right));
    write_inputs(&root,&wardrobe,&edits);
    let template=wardrobe.context();
    let piece_id="single-leg/piece";
    let definitions=[("foot",215.,183.,220,516),("ankle",50.,172.,206,120),
        ("calf",300.,287.,344,300),("knee",72.,302.,362,173),("shaft",132.,371.,445,317),("cuff",45.,392.,470,108)];
    let mut start=0.;let mut rows=Vec::new();let mut dimensions=Vec::new();let mut relaxed_areas=Vec::new();
    for (region,length,circumference,needles,courses) in definitions {
        let d=json!({"region":region,"start_mm":start,"length_mm":length,"circumference_mm":circumference});
        rows.push(json!({"dimensions":d,"needles":needles,"courses":courses}));
        dimensions.push(d);start+=length;relaxed_areas.push(length*circumference);
    }
    let table=json!({"id":"synthetic-regional-fit-table","revision":1});
    let size_chart=json!({"version":1,"body_table":{"key":table,"data":{"source":"synthetic nominal region fixture, not anatomical measurement",
        "bodies":[{"key":template.body.key,"data":dimensions}]}},"sizes":[{"key":template.rest_pattern.key,
        "data":{"label":"Synthetic path","body_table":table,"heel_position_mm":205.,"toe_allowance_mm":3.,"regions":rows}}]});
    let coord=|needle:u32,course:u32|json!({"needle":{"index":needle,"fraction":0.},"course":{"index":course,"fraction":0.},"u_winding":0});
    // Authored before export: two actual source faces, same 3351 address.
    // This is a synthetic chart path, not a claim these raw body faces are anatomical calf.
    let map=json!({"version":1,"piece_id":piece_id,"product":template.product.key,"body_asset":template.body.key,
        "rest_pattern":template.rest_pattern.key,"side":"left","body_topology_sha256":STANDARD_BODY_TOPOLOGY,
        "chart":{"chart_id":"nominal-regional-fit-path","mapping_version":1,"region":"calf","course_end":"closed",
            "start_mm":265.,"length_mm":300.,"circumference_mm":287.,"needle_count":344,"course_count":300},
        "faces":[{"source_triangle":5943,"source_vertices":[2687,3351,2690],"corners":[coord(120,55),coord(100,110),coord(100,0)]},
                 {"source_triangle":5750,"source_vertices":[2743,3351,3352],"corners":[coord(100,220),coord(100,110),coord(120,150)]}]});
    fs::write(root.join("chart_map.json"),serde_json::to_vec_pretty(&map).unwrap()).unwrap();
    // The existing V1 ledger must consume the same LOD0 receipt even when the
    // package carries the separate optional retained-LOD receipt.
    let package=root.join("open-chart");let generated=run_chart_retained(&root,&package);
    assert!(generated.status.success(),"actual selected source path fixture: {}",String::from_utf8_lossy(&generated.stderr));
    assert!(package.join("chart_retained_lods.json").exists());
    let chart_path=package.join("chart_samples.json");
    let glb_path=package.join("stocking_lod0.glb");
    let sidecar:Value=serde_json::from_slice(&fs::read(&chart_path).unwrap()).unwrap();
    assert_eq!(sidecar["lods"][0]["glb_sha256"],sha_file(&glb_path));
    let (doc,bin)=glb_read(&glb_path);let primitive=&doc["meshes"][0]["primitives"][0];
    let (indices,count)=accessor(&doc,&bin,&primitive["indices"],4,5125);
    let (positions,pcount)=accessor(&doc,&bin,&primitive["attributes"]["POSITION"],12,5126);
    let pos=|vertex:usize| {
        assert!(vertex<pcount);
        std::array::from_fn::<_,3,_>(|i|f64::from(f32::from_le_bytes(positions[vertex*12+i*4..vertex*12+i*4+4].try_into().unwrap())))
    };
    let find_edge=|source:usize,from:usize,to:usize|->(Value,[f64;3],[f64;3]){
        for t in sidecar["lods"][0]["triangles"].as_array().unwrap(){
            if uint(&t["source_triangle"])!=source{continue;}
            let original=std::array::from_fn::<_,3,_>(|i|uint(&t["source_vertices"][i]));
            let find=|id| {
                let i=original.iter().position(|&v|v==id).unwrap();
                t["corners"].as_array().unwrap().iter().position(|c| (0..3).all(|k|num(&c["barycentric"][k])==if k==i {1.}else{0.}))
            };
            if let (Some(a),Some(b))=(find(from),find(to)){
                let tri=uint(&t["output_triangle"]);assert!(tri*3+2<count);
                let va=u32le(&indices[(tri*3+a)*4..(tri*3+a+1)*4]);
                let vb=u32le(&indices[(tri*3+b)*4..(tri*3+b+1)*4]);
                assert_eq!(va,uint(&t["corners"][a]["output_vertex"]));assert_eq!(vb,uint(&t["corners"][b]["output_vertex"]));
                return (json!({"output_triangle":tri,"from_corner":a,"to_corner":b}),pos(va),pos(vb));
            }
        }
        panic!("actual output lacks authored original-corner edge {source} {from}->{to}")
    };
    let (e0,p0,p1)=find_edge(5943,2690,3351);
    let (e1,q1,p2)=find_edge(5750,3351,2743);
    assert_eq!(p1,q1,"shared actual exported source point differs");
    let arc=[(p0,p1),(q1,p2)].iter().map(|(a,b)|(0..3).map(|i|(a[i]-b[i]).powi(2)).sum::<f64>().sqrt()).sum::<f64>()*1000.;
    let projection=((p0[1]-p1[1]).abs()+(q1[1]-p2[1]).abs())*1000.;
    assert!(arc>projection&&arc<220.&&projection>0.,"actual measured arc {arc}, projected {projection}");
    let edges=json!([e0,e1]);
    let segment=json!({"reference":{"start_mm":0.,"end_mm":220.},"axial":edges,"projection_axis":[0.,1.,0.],"hoop":edges});
    let regions:Vec<_>=definitions.iter().enumerate().map(|(i,(region,..))|{
        if i==2{json!({"region":region,"segments":[segment]})}else{json!({"region":region})}
    }).collect();
    let mut request=json!({"version":1,"binding":{"piece_id":piece_id,"product":template.product.key,"body_asset":template.body.key,
        "rest_pattern":template.rest_pattern.key,"side":"left","body_topology_sha256":STANDARD_BODY_TOPOLOGY,
        "glb_sha256":sha_file(&glb_path),"chart_samples_sha256":sha_file(&chart_path)},"size_chart":size_chart,"regions":regions});
    let input=root.join("regional-request.json");
    let write=|q:&Value|fs::write(&input,serde_json::to_vec_pretty(q).unwrap()).unwrap();
    let originals:Vec<_>=fs::read_dir(&package).unwrap().map(|f|{
        let f=f.unwrap().path();let hash=sha_file(&f);(f,hash)
    }).collect();
    write(&request);
    let output=package.join("regional_fit.json");
    let actual=run_regional_fit(&package,&input,&output);
    assert!(actual.status.success(),"regional fit: {}",String::from_utf8_lossy(&actual.stderr));
    let report:Value=serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    let q=&report["regional"]["regions"][2];let s=&q["segments"][0];
    let near=|a:&Value,b:f64|assert!((num(a)-b).abs()<=1e-9*b.abs().max(1.),"{a} vs {b}");
    near(&s["axial_surface_mm"],arc);near(&s["projected_axial_mm"],projection);near(&s["projection_gap_mm"],arc-projection);
    near(&s["axial_stretch"],arc/220.);near(&q["reference_length_mm"]["reference"],300.);
    near(&q["reference_length_mm"]["mapped"],220.);near(&q["reference_length_mm"]["unresolved"],80.);
    assert!(s["hoop_stretch"].is_null()&&s["shear_cos"].is_null()&&s["area_ratio"].is_null());
    assert_eq!(report["observations"][0]["hoop"]["reason"],"not_closed");
    assert!(report["regional"]["retained_g"]["reference"].is_null()&&q["reference_area_m2"]["reference"].is_null());
    println!("REGIONAL_FIT_218 actual LOD0 arc={arc:.9} mm projection={projection:.9} mm mapped=220 mm reference=300 mm gap=80 mm");

    assert!(report.get("chart_gradients").is_none(), "legacy reports must not gain fields");
    let selected = uint(&e0["output_triangle"]);
    let face = sidecar["lods"][0]["triangles"].as_array().unwrap().iter()
        .find(|row| uint(&row["output_triangle"]) == selected).unwrap();
    let selection = json!({"output_triangle":selected,"source_triangle":5943,"source_vertices":[2687,3351,2690]});
    let mut chart_request = request.clone();
    chart_request["chart_triangles"] = json!([selection]);
    write(&chart_request);
    let chart_out = root.join("local-chart-fit.json");
    let result = run_regional_fit(&package,&input,&chart_out);
    assert!(result.status.success(),"local chart fit: {}",String::from_utf8_lossy(&result.stderr));
    let chart_report:Value = serde_json::from_slice(&fs::read(&chart_out).unwrap()).unwrap();
    assert_eq!(chart_report["regional"], report["regional"]);
    assert_eq!(chart_report["observations"], report["observations"]);
    let gradients = chart_report["chart_gradients"].as_array().unwrap();
    assert_eq!(gradients.len(), 1);
    let local = &gradients[0];
    assert_eq!(local["source_vertices"], json!([2687,3351,2690]));
    assert_eq!(local["output_triangle"], json!(selected));
    assert_eq!(local["scope"], "local_generated_lod0_bind_triangle_relative_to_authored_nominal_chart");
    // The authored 2690 -> 3351 edge is exactly axial. Independently
    // recover Fv there and Fu from the third packed corner, using only
    // the declared map and its source barycentric support (not cached samples).
    let from = uint(&e0["from_corner"]);
    let to = uint(&e0["to_corner"]);
    let third = (0..3).find(|&i| i != from && i != to).unwrap();
    let third_vertex = u32le(&indices[(selected*3+third)*4..(selected*3+third+1)*4]);
    let p3 = pos(third_vertex);
    let bary = &face["corners"][third]["barycentric"];
    let du = num(&bary[0]) * (20. / 344.) * 0.287;
    let dv = (num(&bary[0])*55. + num(&bary[1])*110.) * 0.001;
    assert!(du > 0.);
    let v = std::array::from_fn::<_,3,_>(|i| (p1[i]-p0[i])/0.110);
    let u = std::array::from_fn::<_,3,_>(|i| (p3[i]-p0[i]-dv*v[i])/du);
    let norm = |x: [f64;3]| x.into_iter().map(|a| a*a).sum::<f64>().sqrt();
    let (su, sv) = (norm(u), norm(v));
    let cos = u.into_iter().zip(v).map(|(a,b)|a*b).sum::<f64>()/(su*sv);
    let gradient = &local["gradient"];
    for (axis, col) in [u,v].into_iter().enumerate() {
        for (k, value) in col.into_iter().enumerate() {
            near(&gradient["columns_m_per_m"][axis][k], value);
        }
    }
    near(&gradient["circumferential_stretch"], su);
    near(&gradient["axial_stretch"], sv);
    near(&gradient["shear_cos"], cos);
    near(&gradient["area_ratio"], su*sv*(1.-cos*cos).sqrt());
    println!("LOCAL_CHART_GRADIENT_218 output={selected} source=5943 U={su:.9} V={sv:.9} shear_cos={cos:.9}");
    fs::remove_file(chart_out).unwrap();

    // Explicit #202 material input binds the actual saved template material,
    // instead of inventing mass from UV, optics or geometry. Same mesh bytes.
    let area=|v|Area {value:v,unit:AreaUnit::Mm2,basis:AreaBasis::RelaxedMaterial,source:Source::Nominal};
    let fabric=Fabric::try_from(template.material.data.fabric_uses().unwrap()).unwrap();
    let mut expected_m=0.;
    let feeds=fabric.uses().iter().map(|f|FeedInput{role:f.role,covering:f.yarn.covering,
        strands:f.yarn.strands.iter().enumerate().map(|(i,_)|{
            let len=Some(Length{value:100.,unit:LengthUnit::M,source:Source::Nominal});expected_m+=100.;
            let basis=if f.yarn.covering==Covering::Plain{LengthBasis::Plain{effective:len}}
                else if i==0{LengthBasis::CoreEffective{effective:len}}else{LengthBasis::CoverFeed{feed:len}};
            StrandInput::Active{boundary:MassBoundary::Supplied,count:CountBasis::AuthoredFinished,length:basis,
                losses:Losses{plying:None,processing:Some(Ratio{value:0.,source:Source::Nominal})}}
        }).collect()}).collect();
    let total_area:f64=relaxed_areas.iter().sum();
    let ledger_input=mass_ledger::LedgerInput{version:mass_ledger::LEDGER_VERSION,area:Some(area(total_area)),feeds};
    let expected_ledger=mass_ledger::evaluate(&fabric,&ledger_input).unwrap();
    let retained=expected_ledger.mass.retained_g.unwrap();
    for (i,a) in relaxed_areas.iter().enumerate(){
        request["regions"][i]["reference_area"]=json!(area(*a));
        request["regions"][i]["area_split"]=json!({"uniform_axial":{"source":"nominal"}});
    }
    request["material"]=json!({"material_asset":template.material.key,"ledger":ledger_input,"allocation":{"uniform_reference_area":{"source":"nominal"}}});
    request["regions"][2]["segments"][0].as_object_mut().unwrap().remove("hoop");
    write(&request);let material_out=root.join("material-fit.json");
    let result=run_regional_fit(&package,&input,&material_out);
    assert!(result.status.success(),"bound material regional fit: {}",String::from_utf8_lossy(&result.stderr));
    let report:Value=serde_json::from_slice(&fs::read(material_out).unwrap()).unwrap();
    let total=&report["regional"];
    assert_eq!(report["observations"][0]["hoop"]["reason"],"not_supplied");
    let mapped_fraction=relaxed_areas[2]/total_area*220./300.;
    near(&total["retained_g"]["reference"],retained);near(&total["retained_g"]["mapped"],retained*mapped_fraction);
    near(&total["retained_g"]["unresolved"],retained*(1.-mapped_fraction));
    near(&total["effective_length_m"]["reference"],expected_m);near(&total["effective_length_m"]["unresolved"],expected_m*(1.-mapped_fraction));
    assert!(num(&total["max_relative_closure_error"])<=1e-9);

    let reject=|q:&Value,reason:&str|{
        write(q);let out=root.join("must-not-create-regional-fit.json");let result=run_regional_fit(&package,&input,&out);
        assert!(!result.status.success()&&!out.exists(),"accepted damaged regional input: {reason}");
        assert!(String::from_utf8_lossy(&result.stderr).contains(reason),"{}",String::from_utf8_lossy(&result.stderr));
    };
    let mut bad=chart_request.clone();bad["chart_triangles"][0]["source_triangle"]=json!(5750);reject(&bad,"ordered vertices mismatch");
    let mut bad=chart_request.clone();bad["chart_triangles"][0]["source_vertices"]=json!([3351,2687,2690]);reject(&bad,"ordered vertices mismatch");
    let mut bad=chart_request.clone();bad["chart_triangles"][0]["output_triangle"]=json!(u32::MAX);reject(&bad,"unmapped chart gradient");
    let mut bad=chart_request.clone();bad["chart_triangles"]=json!([selection,selection]);reject(&bad,"duplicate chart gradient");
    let mut bad=chart_request.clone();bad["chart_triangles"]=json!(vec![selection;257]);reject(&bad,"1..=256");
    let mut bad=request.clone();bad["binding"]["side"]=json!("right");reject(&bad,"binding");
    let mut bad=request.clone();bad["binding"]["glb_sha256"]=json!("0".repeat(64));reject(&bad,"stale LOD0");
    let mut bad=request.clone();bad["binding"]["chart_samples_sha256"]=json!("0".repeat(64));reject(&bad,"chart samples SHA256");
    let mut bad=request.clone();bad["size_chart"]["sizes"][0]["key"]["revision"]=json!(99);reject(&bad,"exact bound rest pattern");
    let mut bad=request.clone();bad["regions"][2]["segments"][0]["reference"]["end_mm"]=json!(221.);reject(&bad,"declared reference interval");
    let mut bad=request.clone();let edge=&mut bad["regions"][2]["segments"][0]["axial"][1];
    let from=edge["from_corner"].clone();edge["from_corner"]=edge["to_corner"].clone();edge["to_corner"]=from;reject(&bad,"noncontiguous");
    let mut bad=request.clone();bad["regions"][2]["segments"][0]["axial"][0]["from_corner"]=json!(3);reject(&bad,"invalid path corner");
    let mut bad=request.clone();bad["regions"][2]["segments"][0]["projection_axis"]=json!([0.,2.,0.]);reject(&bad,"unit vector");
    let mut bad=request.clone();bad["material"]["material_asset"]["revision"]=json!(999);reject(&bad,"foreign material asset");
    let saved_glb=fs::read(&glb_path).unwrap();let mut stale=saved_glb.clone();let end=stale.len()-1;stale[end]^=1;
    fs::write(&glb_path,&stale).unwrap();reject(&request,"LOD0 GLB SHA256");fs::write(&glb_path,&saved_glb).unwrap();
    let wardrobe_path=package.join("wardrobe.json");let saved=fs::read(&wardrobe_path).unwrap();let mut stale=saved.clone();stale.push(b' ');
    fs::write(&wardrobe_path,&stale).unwrap();reject(&request,"wardrobe SHA256");fs::write(&wardrobe_path,&saved).unwrap();
    let map_path=package.join("chart_map.json");let saved=fs::read(&map_path).unwrap();let mut stale=saved.clone();stale.push(b' ');
    fs::write(&map_path,&stale).unwrap();reject(&request,"chart map SHA256");fs::write(&map_path,&saved).unwrap();
    let preview_path=package.join("body_preview.obj");let saved=fs::read(&preview_path).unwrap();let original=std::str::from_utf8(&saved).unwrap();
    let mut reversed=false;let mut stale=String::new();
    for line in original.lines(){
        if line.starts_with("f ")&&!reversed{
            let mut p:Vec<_>=line.split_whitespace().collect();p.swap(1,2);stale.push_str(&p.join(" "));reversed=true;
        }else{stale.push_str(line);}
        stale.push('\n');
    }
    assert!(reversed);fs::write(&preview_path,&stale).unwrap();reject(&request,"body topology SHA256");fs::write(&preview_path,&saved).unwrap();
    // Rehashed tampered GLBs: update both sidecar and request hashes so
    // these exercise the generated structure/bind checks, not stale SHA.
    let pack=|json_bytes:&[u8],binary:&[u8]|{
        let mut j=json_bytes.to_vec();j.resize(j.len().div_ceil(4)*4,b' ');
        let mut b=binary.to_vec();b.resize(b.len().div_ceil(4)*4,0);
        let total=12+8+j.len()+8+b.len();let mut result=Vec::new();
        result.extend_from_slice(b"glTF");result.extend_from_slice(&2u32.to_le_bytes());result.extend_from_slice(&(total as u32).to_le_bytes());
        result.extend_from_slice(&(j.len() as u32).to_le_bytes());result.extend_from_slice(b"JSON");result.extend_from_slice(&j);
        result.extend_from_slice(&(b.len() as u32).to_le_bytes());result.extend_from_slice(b"BIN\0");result.extend_from_slice(&b);result
    };
    let original_sidecar=fs::read(&chart_path).unwrap();
    let reject_rehashed=|j:&[u8],binary:&[u8],reason:&str|{
        fs::write(&glb_path,pack(j,binary)).unwrap();
        let mut changed=sidecar.clone();let digest=sha_file(&glb_path);
        changed["lods"][0]["glb_sha256"]=json!(digest);
        fs::write(&chart_path,serde_json::to_vec_pretty(&changed).unwrap()).unwrap();
        let mut bad=request.clone();bad["binding"]["glb_sha256"]=json!(digest);bad["binding"]["chart_samples_sha256"]=json!(sha_file(&chart_path));
        reject(&bad,reason);
        fs::write(&glb_path,&saved_glb).unwrap();fs::write(&chart_path,&original_sidecar).unwrap();
    };
    let mut bad=doc.clone();bad["skins"][0]["joints"].as_array_mut().unwrap().swap(2,8);
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"skin joint order");
    let mut bad=doc.clone();bad["nodes"][2]["name"]=json!("thigh_r");
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"joint name, hierarchy or bind translation");
    let mut bad=doc.clone();bad["nodes"][1]["children"].as_array_mut().unwrap().swap(0,1);
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"joint name, hierarchy or bind translation");
    let mut bad=doc.clone();bad["nodes"][2]["translation"][0]=json!(100.);
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"bind translation");
    let a=&doc["accessors"][uint(&doc["skins"][0]["inverseBindMatrices"])];
    let view=&doc["bufferViews"][uint(&a["bufferView"])];let at=uint(&view["byteOffset"])+a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let mut bad_bin=bin.clone();bad_bin[at..at+4].copy_from_slice(&2_f32.to_le_bytes());
    reject_rehashed(&serde_json::to_vec(&doc).unwrap(),&bad_bin,"inverse bind matrix");
    let mut bad=doc.clone();bad["meshes"][0]["primitives"][0]["extensions"]=json!({"KHR_draco_mesh_compression":{"bufferView":0,"attributes":{"POSITION":0}}});
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"primitive fields");
    let mut bad=doc.clone();let position_view=uint(&doc["accessors"][uint(&primitive["attributes"]["POSITION"])]["bufferView"]);
    bad["bufferViews"][position_view]["extensions"]=json!({"EXT_meshopt_compression":{"buffer":0,"byteOffset":0,"byteLength":12,"byteStride":12,"count":1,"mode":"ATTRIBUTES"}});
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"buffer view fields");
    let mut bad=doc.clone();bad["nodes"][14]["extensions"]=json!({"EXT_mesh_gpu_instancing":{"attributes":{"TRANSLATION":0}}});
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"garment node fields");
    let mut bad=doc.clone();bad["extensionsUsed"].as_array_mut().unwrap().push(json!("KHR_draco_mesh_compression"));
    reject_rehashed(&serde_json::to_vec(&bad).unwrap(),&bin,"geometry extension");
    let raw_json=serde_json::to_string(&doc).unwrap();let duplicate=raw_json.replacen("\"version\":\"2.0\"","\"version\":\"2.0\",\"version\":\"2.0\"",1);
    assert_ne!(raw_json,duplicate);reject_rehashed(duplicate.as_bytes(),&bin,"duplicate chart map key");
    // Even a caller-rehashed sidecar cannot substitute conflicting stitch
    // coordinates: the consumer recomputes the used corner from the saved map.
    let saved=fs::read(&chart_path).unwrap();let mut changed=sidecar.clone();
    let first=&request["regions"][2]["segments"][0]["axial"][0];let tri=uint(&first["output_triangle"]);let corner=uint(&first["from_corner"]);
    let t=changed["lods"][0]["triangles"].as_array_mut().unwrap().iter_mut().find(|t|uint(&t["output_triangle"])==tri).unwrap();
    t["corners"][corner]["sample"]["reference"]["address"]["course"]["index"]=json!(99);
    fs::write(&chart_path,serde_json::to_vec_pretty(&changed).unwrap()).unwrap();let mut bad=request.clone();bad["binding"]["chart_samples_sha256"]=json!(sha_file(&chart_path));
    reject(&bad,"does not replay");fs::write(&chart_path,&saved).unwrap();
    write(&request);let previous=fs::read(&output).unwrap();let occupied=run_regional_fit(&package,&input,&output);
    assert!(!occupied.status.success()&&fs::read(&output).unwrap()==previous);
    for (file,hash) in originals{assert_eq!(sha_file(&file),hash,"changed original package file {}",file.display());}
    fs::remove_dir_all(root).unwrap();
}

fn run_chart_retained(path:&Path,out:&Path)->std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("single-leg").arg("--wardrobe").arg(path.join("wardrobe.json"))
        .arg("--overrides").arg(path.join("leg_overrides.json"))
        .arg("--chart-map").arg(path.join("chart_map.json")).arg("--chart-retained-lods")
        .arg("--out").arg(out).output().unwrap()
}

// Compare actual serialized JSON subtrees, not parsed f64 Values. Suppress
// insignificant whitespace outside quoted strings but keep decimal tokens
// byte-for-byte; a second decimal parse must not hide a one-ULP change.
fn raw_chart_fields(text:&str,key:&str)->Vec<Vec<u8>>{
    let marker=format!("\"{key}\":");
    text.match_indices(marker.as_str()).map(|(start,_)|{
        let tail=text[start+marker.len()..].trim_start();
        assert!(tail.starts_with('{')||tail.starts_with('['));
        let (mut depth,mut quoted,mut escaped)=(0usize,false,false);
        let mut output=Vec::new();
        for b in tail.bytes(){
            if quoted {
                output.push(b);
                if escaped{escaped=false;}else if b==b'\\'{escaped=true;}else if b==b'"'{quoted=false;}
            } else {
                if b.is_ascii_whitespace(){continue;}
                output.push(b);
                match b {
                    b'"'=>quoted=true,
                    b'{'|b'['=>depth+=1,
                    b'}'|b']'=>{depth-=1;if depth==0{return output;}},
                    _=>{},
                }
            }
        }
        panic!("unterminated generated {key} field");
    }).collect()
}

#[test]
fn actual_retained_lod_faces_keep_exact_v1_reference_and_explicit_losses() {
    use std::collections::{BTreeMap,BTreeSet};
    let root=root();
    let fixture:Value=serde_json::from_str(include_str!("../../../validation/chart-retained-lods-v1/interior-faces.json")).unwrap();
    for side in [LegSide::Left,LegSide::Right] {
        let mut map=open_chart_inputs(&root,side);
        let side_label=if side==LegSide::Left{"left"}else{"right"};
        map["faces"].as_array_mut().unwrap().extend(fixture[side_label].as_array().unwrap().iter().cloned());
        // Explicit synthetic local source fans and the existing seam fixture.
        // The chart values are authored, not projected onto the actual body.
        fs::write(root.join("chart_map.json"),serde_json::to_vec(&map).unwrap()).unwrap();
        let out=root.join(format!("retained-{side:?}"));
        let result=run_chart_retained(&root,&out);
        assert!(result.status.success(),"{side:?}: {}",String::from_utf8_lossy(&result.stderr));
        let v1_text=fs::read_to_string(out.join("chart_samples.json")).unwrap();
        let receipt_text=fs::read_to_string(out.join("chart_retained_lods.json")).unwrap();
        let v1:Value=serde_json::from_str(&v1_text).unwrap();
        let receipt:Value=serde_json::from_str(&receipt_text).unwrap();
        let v1_samples=raw_chart_fields(&v1_text,"sample");
        let v1_bary=raw_chart_fields(&v1_text,"barycentric");
        let kept_samples=raw_chart_fields(&receipt_text,"sample");
        let kept_bary=raw_chart_fields(&receipt_text,"barycentric");
        let raw_ordinal:BTreeMap<_,_>=v1["lods"][0]["triangles"].as_array().unwrap().iter().enumerate()
            .map(|(i,t)|(uint(&t["output_triangle"]),i)).collect();
        let mut kept_corner_ordinal=0;
        let manifest:Value=serde_json::from_slice(&fs::read(out.join("single_leg_manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["chart_reference"]["lod0_only"],true);
        assert_eq!(manifest["chart_retained_lods"]["file"],"chart_retained_lods.json");
        assert_eq!(receipt["version"],1);
        for field in ["piece_id","product","body_asset","rest_pattern","side","body_topology_sha256","chart_map_sha256"] {assert_eq!(receipt[field],v1[field]);}
        assert_eq!(receipt["chart_samples_sha256"],sha_file(&out.join("chart_samples.json")));
        assert_eq!(receipt["chart_map_sha256"],sha_file(&out.join("chart_map.json")));
        assert_eq!(receipt["lod0_glb_sha256"],sha_file(&out.join("stocking_lod0.glb")));
        let authored: BTreeMap<_,_>=v1["lods"][0]["triangles"].as_array().unwrap().iter().map(|t|(uint(&t["output_triangle"]),t)).collect();
        assert!(authored.len()>150);
        let (doc0,bin0)=glb_read(&out.join("stocking_lod0.glb"));
        let primitive0=&doc0["meshes"][0]["primitives"][0];
        let (indices0,count0)=accessor(&doc0,&bin0,&primitive0["indices"],4,5125);
        let mut total_retained=0;let mut total_lost=0;
        for (j,lod) in receipt["lods"].as_array().unwrap().iter().enumerate() {
            let level=j+1;
            assert_eq!(uint(&lod["lod"]),level);
            assert_eq!(v1["lods"][level]["status"],"unavailable_lod");
            assert_eq!(v1["lods"][level]["mapped_triangles"],0);
            assert!(v1["lods"][level].get("triangles").is_none());
            let file=format!("stocking_lod{level}.glb");
            assert_eq!(lod["file"],file);
            let path=out.join(&file);
            assert_eq!(lod["glb_sha256"],sha_file(&path));
            glb_check(&path,side,level,&manifest["lods"][level]);
            let (doc,bin)=glb_read(&path);
            let primitive=&doc["meshes"][0]["primitives"][0];
            let (indices,count)=accessor(&doc,&bin,&primitive["indices"],4,5125);
            let mut source_seen=BTreeSet::new();let mut dest_seen=BTreeSet::new();
            let mut collapsed=0;let mut replaced=0;
            for face in lod["faces"].as_array().unwrap(){
                let source_triangle=uint(&face["lod0_triangle"]);
                assert!(source_seen.insert(source_triangle));
                let original=authored[&source_triangle];
                assert_eq!(face["source_triangle"],original["source_triangle"]);
                assert_eq!(face["source_vertices"],original["source_vertices"]);
                match face["status"].as_str().unwrap(){
                    "retained"=>{
                        let output_triangle=uint(&face["output_triangle"]);
                        assert!(dest_seen.insert(output_triangle));assert!(output_triangle<count/3 && source_triangle<count0/3);
                        let corners=face["corners"].as_array().unwrap();assert_eq!(corners.len(),3);
                        for (k,corner) in corners.iter().enumerate(){
                            let original=&original["corners"][k];
                            let a=uint(&corner["lod0_vertex"]);let b=uint(&corner["output_vertex"]);
                            assert_eq!(a,uint(&original["output_vertex"]));
                            assert_eq!(a,u32le(&indices0[(source_triangle*3+k)*4..(source_triangle*3+k+1)*4]));
                            assert_eq!(b,u32le(&indices[(output_triangle*3+k)*4..(output_triangle*3+k+1)*4]));
                            assert_eq!(corner["barycentric"],original["barycentric"]);
                            assert_eq!(corner["sample"],original["sample"],"address, winding, phase and rest identity must be exact");
                            let original_corner=raw_ordinal[&source_triangle]*3+k;
                            assert_eq!(kept_samples[kept_corner_ordinal],v1_samples[original_corner],"retained sample decimal tokens differ");
                            assert_eq!(kept_bary[kept_corner_ordinal],v1_bary[original_corner],"retained barycentric decimal tokens differ");
                            kept_corner_ordinal+=1;
                            // Actual contact-off fixture: POSITION as well as
                            // immutable UV and skin streams are byte-identical
                            // for a retained original corner. Normals/tangents
                            // may legitimately differ after LOD processing.
                            for (attribute,width,component) in [("POSITION",12,5126),("TEXCOORD_0",8,5126),("JOINTS_0",8,5123),("WEIGHTS_0",16,5126)] {
                                let (before,n0)=accessor(&doc0,&bin0,&primitive0["attributes"][attribute],width,component);
                                let (after,n)=accessor(&doc,&bin,&primitive["attributes"][attribute],width,component);
                                assert!(a<n0&&b<n);
                                assert_eq!(&before[a*width..(a+1)*width],&after[b*width..(b+1)*width]);
                            }
                        }
                    }
                    "lost_collapsed"=>{collapsed+=1;assert!(face.get("output_triangle").is_none()&&face.get("corners").is_none());}
                    "lost_replaced"=>{replaced+=1;assert!(face.get("output_triangle").is_none()&&face.get("corners").is_none());}
                    status=>panic!("unexpected actual face fate {status}"),
                }
            }
            assert_eq!(source_seen.len(),authored.len());
            assert_eq!(uint(&lod["authored_lod0_triangles"]),authored.len());
            assert_eq!(uint(&lod["lost_collapsed"]),collapsed);
            assert_eq!(uint(&lod["lost_replaced"]),replaced);
            assert_eq!(uint(&lod["retained_triangles"]),dest_seen.len());
            assert_eq!(dest_seen.len()+collapsed+replaced,authored.len());
            assert_eq!(uint(&lod["total_triangles"]),count/3);
            assert_eq!(uint(&lod["unmapped_output_triangles"]),count/3-dest_seen.len());
            assert_eq!(lod["unprovided_lod0_triangles"],v1["lods"][0]["unprovided_triangles"]);
            // A lower LOD may retain none of a sparse authored map; report
            // that exact outcome rather than relaxing or fabricating a map.
            eprintln!("{side:?} LOD{level}: authored={} retained={} collapsed={collapsed} replaced={replaced} output={}",authored.len(),dest_seen.len(),count/3);
            total_retained+=dest_seen.len();total_lost+=collapsed+replaced;
        }
        assert_eq!(v1_samples.len(),authored.len()*3);
        assert_eq!(v1_bary.len(),v1_samples.len());
        assert_eq!(kept_samples.len(),kept_corner_ordinal);
        assert_eq!(kept_bary.len(),kept_corner_ordinal);
        assert!(total_retained>0,"no actual exact retained face in broad sparse fixture");
        assert!(total_lost>0,"no actual collapsed/replaced face in broad sparse fixture");
        if side==LegSide::Left {
            let prior=root.join("ordinary-chart-v1");
            let baseline=run_chart(&root,&prior);assert!(baseline.status.success(),"{}",String::from_utf8_lossy(&baseline.stderr));
            assert!(!prior.join("chart_retained_lods.json").exists());
            for file in ["chart_samples.json","chart_map.json","stocking_lod0.glb","stocking_lod1.glb","stocking_lod2.glb","body_preview.obj","wardrobe.json","leg_overrides.json"]{
                assert_eq!(fs::read(prior.join(file)).unwrap(),fs::read(out.join(file)).unwrap());
            }
            let mut current=manifest.clone();current.as_object_mut().unwrap().remove("chart_retained_lods");
            let original:Value=serde_json::from_slice(&fs::read(prior.join("single_leg_manifest.json")).unwrap()).unwrap();
            assert_eq!(original,current);
        }
        if side==LegSide::Right {
            let replay=root.join("retained-replay");let replay_result=run_chart_retained(&out,&replay);
            assert!(replay_result.status.success(),"{}",String::from_utf8_lossy(&replay_result.stderr));
            for file in ["chart_retained_lods.json","chart_samples.json","chart_map.json","stocking_lod0.glb","stocking_lod1.glb","stocking_lod2.glb","single_leg_manifest.json"]{
                assert_eq!(fs::read(replay.join(file)).unwrap(),fs::read(out.join(file)).unwrap());
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn retained_lod_option_requires_chart_map_and_disallows_duplicate_switch() {
    let root=root();let out=root.join("must-not-exist");
    for (switches,expected) in [(vec!["--chart-retained-lods"],"requires --chart-map"),
        (vec!["--chart-retained-lods","--chart-retained-lods"],"duplicate single-leg option")]{
        let result=Command::new(env!("CARGO_BIN_EXE_reachin-cli")).arg("single-leg").args(switches).arg("--out").arg(&out).output().unwrap();
        assert!(!result.status.success()&&!out.exists());assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
    }
    fs::remove_dir_all(root).unwrap();
}

fn run_wear_targets(package:&Path,fit:&Path,input:&Path,out:&Path)->std::process::Output{
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("wear-targets").arg("--package").arg(package).arg("--fit-input").arg(fit)
        .arg("--input").arg(input).arg("--out").arg(out).output().unwrap()
}

#[test]
fn actual_400mm_static_wear_targets_replay_preserves_one_bind_asset() {
    for side in [LegSide::Left, LegSide::Right] {
        check_wear_side(side);
    }
}

fn check_wear_side(side: LegSide) {
    use reachin_core::{fabric::{Fabric,Source},industrial::Covering,mass_ledger::{self,Area,AreaBasis,AreaUnit,CountBasis,FeedInput,Length,LengthBasis,LengthUnit,Losses,MassBoundary,Ratio,StrandInput}};
    use serde_json::json;
    let left=side==LegSide::Left;
    let root=root();let mut r=recipe(BuiltinMannequin::Cc0FemaleStandard);
    r.textile.weave_type=reachin_core::WeaveType::MicroRib; r.textile.base_color=[0.96;3]; r.textile.top_color=Some([0.96;3]);
    r.silhouette.cut_type=CutType::KneeHigh;r.silhouette.open_toe=true;r.silhouette.s_start=0.065;r.silhouette.s_end=0.48;
    r.industrial.relaxed_length_mm=400.;r.industrial.tension.as_mut().unwrap().contact=false;
    let (wardrobe,edits)=input_documents(r,Some(if left{LegSide::Right}else{LegSide::Left}));
    write_inputs(&root,&wardrobe,&edits);let template=wardrobe.context();
    let definitions=[("foot",120.,183.,220,120),("ankle",40.,172.,206,40),("calf",150.,287.,344,150),
        ("knee",40.,302.,362,40),("shaft",35.,371.,445,35),("cuff",15.,392.,470,15)];
    let mut start=0.;let mut rows=Vec::new();let mut dims=Vec::new();let mut areas=Vec::new();
    for (region,length,circumference,needles,courses) in definitions{
        let d=json!({"region":region,"start_mm":start,"length_mm":length,"circumference_mm":circumference});
        rows.push(json!({"dimensions":d,"needles":needles,"courses":courses}));dims.push(d);start+=length;areas.push(length*circumference);
    }
    assert_eq!(start,400.);
    let table=json!({"id":"wear-targets-synthetic-table","revision":1});
    let size_chart=json!({"version":1,"body_table":{"key":table,"data":{"source":"synthetic nominal 400 mm chart, not anatomical observation",
        "bodies":[{"key":template.body.key,"data":dims}]}},"sizes":[{"key":template.rest_pattern.key,"data":{"label":"Nominal 400 mm knee-high",
        "body_table":table,"heel_position_mm":110.,"toe_allowance_mm":5.,"regions":rows}}]});
    let coord=|needle:u32,course:u32|json!({"needle":{"index":needle,"fraction":0.},"course":{"index":course,"fraction":0.},"u_winding":0});
    // Separate 400 mm declared whole product reference, with the observed
    // synthetic calf-region path explicitly authored at local 0/55/110 mm.
    // Not a relabel of the earlier 300 mm fixture or an anatomical claim.
    let mut map=json!({"version":1,"piece_id":"single-leg/piece","product":template.product.key,"body_asset":template.body.key,
        "rest_pattern":template.rest_pattern.key,"side":side,"body_topology_sha256":STANDARD_BODY_TOPOLOGY,
        "chart":{"chart_id":"wear-targets-400mm","mapping_version":1,"region":"calf","course_end":"closed","start_mm":160.,
            "length_mm":150.,"circumference_mm":287.,"needle_count":344,"course_count":150},
        "faces":[{"source_triangle":5943,"source_vertices":[2687,3351,2690],"corners":[coord(120,27),coord(100,55),coord(100,0)]},
                 {"source_triangle":5750,"source_vertices":[2743,3351,3352],"corners":[coord(100,110),coord(100,55),coord(120,75)]}]});
    if !left {
        map["faces"]=json!([
            {"source_triangle":1956,"source_vertices":[757,759,1416],"corners":[coord(120,27),coord(100,0),coord(100,55)]},
            {"source_triangle":1767,"source_vertices":[807,1415,1416],"corners":[coord(100,110),coord(120,75),coord(100,55)]}
        ]);
    }
    fs::write(root.join("chart_map.json"),serde_json::to_vec_pretty(&map).unwrap()).unwrap();
    let package=root.join("knee-high-400");let generated=run_chart(&root,&package);
    assert!(generated.status.success(),"actual 400 mm nominal source fixture: {}",String::from_utf8_lossy(&generated.stderr));
    let glb=package.join("stocking_lod0.glb");let sidecar_path=package.join("chart_samples.json");
    let sidecar:Value=serde_json::from_slice(&fs::read(&sidecar_path).unwrap()).unwrap();
    let (doc,bin)=glb_read(&glb);let primitive=&doc["meshes"][0]["primitives"][0];
    let (indices,count)=accessor(&doc,&bin,&primitive["indices"],4,5125);let (positions,_)=accessor(&doc,&bin,&primitive["attributes"]["POSITION"],12,5126);
    let pos=|v:usize|std::array::from_fn::<_,3,_>(|i|f64::from(f32::from_le_bytes(positions[v*12+i*4..v*12+i*4+4].try_into().unwrap())));
    let edge=|source:usize,from:usize,to:usize|->(Value,[f64;3],[f64;3]){
        for t in sidecar["lods"][0]["triangles"].as_array().unwrap(){
            if uint(&t["source_triangle"])!=source{continue;}
            let ids=std::array::from_fn::<_,3,_>(|i|uint(&t["source_vertices"][i]));
            let original=|id|{let k=ids.iter().position(|&v|v==id).unwrap();t["corners"].as_array().unwrap().iter().position(|c|(0..3).all(|i|num(&c["barycentric"][i])==if i==k{1.}else{0.}))};
            if let (Some(a),Some(b))=(original(from),original(to)){
                let tix=uint(&t["output_triangle"]);assert!(tix*3+2<count);
                let va=u32le(&indices[(tix*3+a)*4..(tix*3+a+1)*4]);let vb=u32le(&indices[(tix*3+b)*4..(tix*3+b+1)*4]);
                assert_eq!(va,uint(&t["corners"][a]["output_vertex"]));assert_eq!(vb,uint(&t["corners"][b]["output_vertex"]));
                return (json!({"output_triangle":tix,"from_corner":a,"to_corner":b}),pos(va),pos(vb));
            }
        }
        panic!("missing actual generated source edge")
    };
    let (e0,p0,p1)=if left{edge(5943,2690,3351)}else{edge(1956,759,1416)};let (e1,q1,p2)=if left{edge(5750,3351,2743)}else{edge(1767,1416,807)};assert_eq!(p1,q1);
    let arc=[(p0,p1),(q1,p2)].iter().map(|(a,b)|(0..3).map(|i|(a[i]-b[i]).powi(2)).sum::<f64>().sqrt()).sum::<f64>()*1000.;
    let projection=((p0[1]-p1[1]).abs()+(q1[1]-p2[1]).abs())*1000.;assert!(arc>projection&&arc<110.);
    let area=|v|Area{value:v,unit:AreaUnit::Mm2,basis:AreaBasis::RelaxedMaterial,source:Source::Nominal};
    let fabric=Fabric::try_from(template.material.data.fabric_uses().unwrap()).unwrap();
    let feeds=fabric.uses().iter().map(|f|FeedInput{role:f.role,covering:f.yarn.covering,strands:f.yarn.strands.iter().enumerate().map(|(i,_)|{
        let len=Some(Length{value:100.,unit:LengthUnit::M,source:Source::Nominal});
        StrandInput::Active{boundary:MassBoundary::Supplied,count:CountBasis::AuthoredFinished,
            length:if f.yarn.covering==Covering::Plain{LengthBasis::Plain{effective:len}}else if i==0{LengthBasis::CoreEffective{effective:len}}else{LengthBasis::CoverFeed{feed:len}},
            losses:Losses{plying:None,processing:Some(Ratio{value:0.,source:Source::Nominal})}}
    }).collect()}).collect();
    let total_area:f64=areas.iter().sum();let ledger=mass_ledger::LedgerInput{version:mass_ledger::LEDGER_VERSION,area:Some(area(total_area)),feeds};
    let expected_mass=mass_ledger::evaluate(&fabric,&ledger).unwrap().mass.retained_g.unwrap();
    let binding=json!({"piece_id":"single-leg/piece","product":template.product.key,"body_asset":template.body.key,"rest_pattern":template.rest_pattern.key,
        "side":side,"body_topology_sha256":STANDARD_BODY_TOPOLOGY,"glb_sha256":sha_file(&glb),"chart_samples_sha256":sha_file(&sidecar_path)});
    let regions:Vec<_>=definitions.iter().enumerate().map(|(i,(region,..))|{
        let mut row=json!({"region":region,"reference_area":area(areas[i]),"area_split":{"uniform_axial":{"source":"nominal"}}});
        if i==2{row["segments"]=json!([{"reference":{"start_mm":0.,"end_mm":110.},"axial":[e0,e1],"projection_axis":[0.,1.,0.]}]);
            row["limits"]=json!({"axial_min":0.8,"axial_max":1.2,"hoop_min":0.8,"hoop_max":1.2,"max_abs_shear":0.5,"source":"nominal"});}row
    }).collect();
    let fit_request=json!({"version":1,"binding":binding,"size_chart":size_chart,"regions":regions,"material":{"material_asset":template.material.key,"ledger":ledger,"allocation":{"uniform_reference_area":{"source":"nominal"}}}});
    let fit_input=root.join("fit-request.json");fs::write(&fit_input,serde_json::to_vec_pretty(&fit_request).unwrap()).unwrap();
    let fit_out=package.join("regional_fit.json");let measured=run_regional_fit(&package,&fit_input,&fit_out);
    assert!(measured.status.success(),"verified actual regional fit: {}",String::from_utf8_lossy(&measured.stderr));
    let fit_bytes=fs::read(&fit_out).unwrap();let fit:Value=serde_json::from_slice(&fit_bytes).unwrap();
    let near=|x:&Value,v:f64|assert!((num(x)-v).abs()<=1e-9*v.abs().max(1.),"{x} vs {v}");
    near(&fit["regional"]["reference_length_mm"]["reference"],400.);near(&fit["regional"]["reference_length_mm"]["mapped"],110.);
    near(&fit["regional"]["retained_g"]["reference"],expected_mass);near(&fit["observations"][0]["axial_surface_mm"],arc);
    let originals:Vec<_>=fs::read_dir(&package).unwrap().map(|f|{let f=f.unwrap().path();let hash=sha_file(&f);(f,hash)}).collect();
    let interval=|region:&str,start:f64,end:f64,surface:f64,projection:f64|json!({"region":region,"reference":{"start_mm":start,"end_mm":end},"surface_mm":surface,"projection_mm":projection});
    let mut surface=Vec::new();
    for (region,length,..) in definitions{
        if region=="calf"{surface.push(interval(region,0.,110.,110.,110.));surface.push(interval(region,110.,150.,40.,40.));}
        else{surface.push(interval(region,0.,length,length,length));}
    }
    let baseline=json!({"source":"nominal","wear_height_mm":400.,"axial":{"displacement":{"mm":0.}},"twist_deg":0.,"heel_offset_mm":0.,
        "toe_allowance_mm":5.,"cuff_roll_mm":0.,"fixed":["near"],"surface":surface});
    let mut down=baseline.clone();down["wear_height_mm"]=json!(320.);down["axial"]=json!({"relative_slip":{"mm":-80.}});
    down["twist_deg"]=json!(15.);down["heel_offset_mm"]=json!(-10.);down["overrides"]=json!([{"anchor":"far","control":{"displacement":{"mm":-60.}}}]);
    let mut bad=down.clone();bad["accumulation"]=json!([{"source_region":"calf","reference":{"start_mm":100.,"end_mm":140.},"destination_region":"ankle"}]);
    let mut ankle=down.clone();ankle["axial"]=json!({"displacement":{"mm":-80.}});ankle["wear_height_mm"]=json!(260.);
    ankle["twist_deg"]=json!(30.);ankle["toe_allowance_mm"]=json!(7.);ankle["cuff_roll_mm"]=json!(5.);
    let laid=ankle["surface"].as_array_mut().unwrap();laid.retain(|s|s["region"]!="shaft"&&!(s["region"]=="calf"&&num(&s["reference"]["start_mm"])==110.));
    let observed=laid.iter_mut().find(|s|s["region"]=="calf").unwrap();observed["surface_mm"]=json!(80.);observed["projection_mm"]=json!(70.);
    ankle["accumulation"]=json!([{"source_region":"calf","reference":{"start_mm":110.,"end_mm":150.},"destination_region":"ankle"}]);
    let mut plan=json!({"version":1,"binding":binding,"fit_request_sha256":sha_file(&fit_input),"expected_reference_length_mm":400.,
        "frame":{"origin_m":[0.,0.,0.],"axis":[0.,1.,0.],"source":"nominal"},
        "anchors":[{"id":"near","role":"local","region":"calf","reference_mm":0.,"source":"nominal"},
            {"id":"far","role":"local","region":"calf","reference_mm":110.,"source":"nominal"},
            {"id":"top","role":"top","region":"cuff","reference_mm":15.,"source":"nominal"},
            {"id":"heel","role":"heel","region":"foot","reference_mm":110.,"source":"nominal"}],"baseline":baseline,
        "commands":[{"op":"set","id":"downshift","targets":down},{"op":"set","id":"invalid_overlap","targets":bad},
                    {"op":"set","id":"ankle_accumulation","targets":ankle},{"op":"reset","id":"restore"}]});
    let request=root.join("wear-state-request.json");let raw=serde_json::to_vec_pretty(&plan).unwrap();fs::write(&request,&raw).unwrap();
    let report_path=root.join("wear-targets.json");let result=run_wear_targets(&package,&fit_input,&request,&report_path);
    assert!(result.status.success(),"actual target replay: {}",String::from_utf8_lossy(&result.stderr));
    let receipt_bytes=fs::read(&report_path).unwrap();let report:Value=serde_json::from_slice(&receipt_bytes).unwrap();let immutable=&report["immutable_reference"];
    near(&immutable["declared_chart_mm"],400.);near(&immutable["resolved_legacy_rest_length_mm"],400.);assert_eq!(immutable["resolved_cut"],"knee_high");
    assert_eq!(immutable["declared_matches_legacy"],true);near(&immutable["actual_verified_retained_g"]["reference"],expected_mass);
    near(&immutable["actual_verified_reference_length_mm"]["unresolved"],290.);
    let base=&report["baseline"];near(&base["reference_partition"]["target_laid_out_reference_mm"],400.);
    let actual_interval=base["interval_comparisons"].as_array().unwrap().iter().find(|x|x["target"]["region"]=="calf"&&num(&x["target"]["reference"]["start_mm"])==0.).unwrap();
    near(&actual_interval["actual_surface_mm"],arc);near(&actual_interval["actual_projection_mm"],projection);near(&actual_interval["surface_deviation_actual_minus_target_mm"],arc-110.);
    assert_eq!(actual_interval["actual_projection_axis_used"],json!([0.,1.,0.]));
    assert_eq!(actual_interval["target_projection_axis_used"],json!([0.,1.,0.]));
    assert_eq!(actual_interval["projection_comparison_status"],"same_explicit_axis");
    near(&actual_interval["projection_deviation_actual_minus_target_mm"],projection-110.);
    assert!(base["height"]["actual_bind_axial_coordinate_mm"].is_null()&&base["twist"]["actual_deg"].is_null());
    let events=report["events"].as_array().unwrap();assert_eq!(events.len(),4);
    assert_eq!(events[0]["accepted"],true);let down=&events[0]["resolution"];
    let near_anchor=&down["anchors"][0];let far_anchor=&down["anchors"][1];let top=&down["anchors"][2];
    assert_eq!(near_anchor["priority"],"fixed");assert_eq!(near_anchor["suppressed_controls"][0]["rule"],"global_axial");near(&near_anchor["actual_bind_displacement_mm"],0.);
    assert_eq!(far_anchor["priority"],"local_override");near(&far_anchor["displacement_deviation_actual_minus_target_mm"],60.);
    assert!(top["actual_relative_slip_mm"].is_null()&&top["actual_bind_displacement_mm"].is_null());
    assert_eq!(events[1]["accepted"],false);assert_eq!(events[1]["effective_after"],"downshift");assert_eq!(events[1]["preserved_resolution"],*down);
    assert!(events[1]["reason"].as_str().unwrap().contains("overlapping"));
    assert_eq!(events[2]["accepted"],true);let accumulation=&events[2]["resolution"];
    near(&accumulation["reference_partition"]["target_laid_out_reference_mm"],325.);
    near(&accumulation["reference_partition"]["target_reserved_accumulation_reference_mm"],40.);
    near(&accumulation["reference_partition"]["target_unassigned_reference_mm"],35.);
    assert!(accumulation["pending_or_conflicting_constraints"].as_array().unwrap().iter().any(|v|v=="target_axial_stretch_outside_explicit_geometric_window"));
    assert_eq!(accumulation["reference_partition"]["reserved_intervals"][0]["destination_region"],"ankle");
    near(&accumulation["toe_allowance"]["nominal_reference_minus_target_mm"],-2.);assert!(accumulation["cuff_roll"]["actual_mm"].is_null());
    assert_eq!(events[3]["resolution"],*base);assert_eq!(report["effective_resolution"],*base);assert_eq!(report["effective_id"],"restore");
    // Edit from a clean baseline, saving and reopening each accepted or rejected step.
    let seed=root.join("seed.json");
    let mut empty=plan.clone();
    empty["commands"]=json!([]);
    fs::write(&seed,serde_json::to_vec(&empty).unwrap()).unwrap();
    use reachin_export::wear_targets::WearSession;
    let mut editor=WearSession::open(&package,&fit_input,&seed).unwrap();
    assert_eq!(editor.side(),side);
    let initial_key=editor.report()["wear_key"].clone();
    for (i,command) in plan["commands"].as_array().unwrap().iter().enumerate(){
        let previous=editor.report()["wear_key"].clone();
        assert_eq!(editor.apply(&command.to_string()).unwrap(),i!=1);
        let encoded=serde_json::to_vec(&editor.report()["events"][i]).unwrap(); assert_eq!(serde_json::from_slice::<Value>(&encoded).unwrap(),events[i]);
        assert_eq!(editor.report()["side_key"],report["side_key"]);
        assert_eq!(editor.report()["wear_key"]==previous,i==1);
        let snapshot=root.join(format!("snapshot-{i}.json"));
        editor.save_snapshot(&snapshot).unwrap();
        assert!(editor.save_snapshot(&snapshot).is_err());
        let opened=WearSession::open(&package,&fit_input,&snapshot).unwrap();
        assert_eq!(opened.report(),editor.report());
        editor=opened;
    }
    assert_eq!(editor.report()["wear_key"],initial_key);
    let paths=editor.report()["fold_handoff"]["material_paths"].clone();
    assert_eq!(paths[0]["axial_points"][0]["checked_stitch_sample"]["reference"]["address"]["chart"]["side"],json!(side));
    for i in [0,1,2,3,4] {
        editor.seek(i).unwrap();
        assert_eq!(editor.position(),(i,4));
        let handoff=&editor.report()["fold_handoff"];
        assert_eq!(handoff["material_paths"],paths);
        assert_eq!(handoff["rest_regions"],size_chart["sizes"][0]["data"]["regions"]);
        if i==2 {assert_eq!(handoff["rejections"][0]["preserved"],"downshift");}
        if i==3 {near(&handoff["reference_partition"]["target_reserved_accumulation_reference_mm"],40.);}
        if i<4 {assert!(editor.apply(r#"{"op":"reset","id":"branch"}"#).is_err());}
        let snapshot=root.join(format!("timeline-{i}.json"));
        let studio_out=root.join(format!("studio-{i}.json"));
        let cli_out=root.join(format!("cli-{i}.json"));
        editor.save_snapshot(&snapshot).unwrap();
        editor.save_report(&studio_out).unwrap();
        assert!(run_wear_targets(&package,&fit_input,&snapshot,&cli_out).status.success());
        assert_eq!(sha_file(&studio_out),sha_file(&cli_out));
    }
    let saved=editor.report().clone();
    assert!(editor.apply(r#"{"op":"reset","id":"restore"}"#).is_err());
    assert_eq!(*editor.report(),saved);
    empty["binding"]["side"]=json!(if left{"right"}else{"left"});
    fs::write(&seed,serde_json::to_vec(&empty).unwrap()).unwrap();
    assert!(WearSession::open(&package,&fit_input,&seed).is_err());
    let reopen=root.join("reopened-plan.json");fs::write(&reopen,&raw).unwrap();let replay=root.join("wear-replay.json");
    assert!(run_wear_targets(&package,&fit_input,&reopen,&replay).status.success());assert_eq!(fs::read(&replay).unwrap(),receipt_bytes);
    let again=root.join("regional-fit-replay.json");assert!(run_regional_fit(&package,&fit_input,&again).status.success());assert_eq!(fs::read(again).unwrap(),fit_bytes);
    assert!(!run_wear_targets(&package,&fit_input,&request,&report_path).status.success());assert_eq!(fs::read(&report_path).unwrap(),receipt_bytes);
    // Same exact actual Y-projected path, but target projection in an X frame:
    // preserve both scalar values and their axes, never subtract unrelated ones.
    // Reversing the axis sign is equivalent because #218 projects absolute edge lengths.
    for (name,axis,comparable) in [("orthogonal",[1.,0.,0.],false),("reversed",[0.,-1.,0.],true)]{
        let mut q=plan.clone();q["frame"]["axis"]=json!(axis);
        let qpath=root.join(format!("axis-{name}.json"));fs::write(&qpath,serde_json::to_vec_pretty(&q).unwrap()).unwrap();
        let qout=root.join(format!("axis-report-{name}.json"));let result=run_wear_targets(&package,&fit_input,&qpath,&qout);
        assert!(result.status.success(),"axis comparison {name}: {}",String::from_utf8_lossy(&result.stderr));
        let r:Value=serde_json::from_slice(&fs::read(qout).unwrap()).unwrap();let base=&r["baseline"];
        let actual=base["interval_comparisons"].as_array().unwrap().iter().find(|x|x["target"]["region"]=="calf"&&num(&x["target"]["reference"]["start_mm"])==0.).unwrap();
        near(&actual["actual_surface_mm"],arc);near(&actual["actual_projection_mm"],projection);
        near(&actual["surface_deviation_actual_minus_target_mm"],arc-110.);
        assert_eq!(actual["actual_projection_axis_used"],json!([0.,1.,0.]));assert_eq!(actual["target_projection_axis_used"],json!(axis));
        if comparable{assert_eq!(actual["projection_comparison_status"],"same_explicit_axis");near(&actual["projection_deviation_actual_minus_target_mm"],projection-110.);}
        else{assert_eq!(actual["projection_comparison_status"],"axis_mismatch");assert!(actual["projection_deviation_actual_minus_target_mm"].is_null());
            assert!(base["pending_or_conflicting_constraints"].as_array().unwrap().iter().any(|v|v=="target_projection_axis_differs_from_verified_path_axis"));}
        // Anchor controls and invalid-command rollback remain independently valid.
        assert_eq!(r["events"][1]["accepted"],false);assert_eq!(r["effective_id"],"restore");
    }
    plan["fit_request_sha256"]=json!("0".repeat(64));fs::write(&request,serde_json::to_vec_pretty(&plan).unwrap()).unwrap();
    let invalid=root.join("must-not-create-wear-targets.json");let rejected=run_wear_targets(&package,&fit_input,&request,&invalid);
    assert!(!rejected.status.success()&&!invalid.exists());assert!(String::from_utf8_lossy(&rejected.stderr).contains("stale or foreign"));
    for (file,hash) in originals{assert_eq!(sha_file(&file),hash,"original generated file changed: {}",file.display());}
    println!("WEAR_TARGETS_223 actual knee-high bind arc={arc:.9} mm projection={projection:.9} mm nominal reference=400, actual assigned=110, target laid=325 reserved=40 unassigned=35");
    if std::env::var_os("REACHIN_KEEP_WEAR_FIXTURE").is_some(){
        fs::write(&request,&raw).unwrap();
        println!("wear fixture {side:?} {}",root.display());
    }else{fs::remove_dir_all(root).unwrap();}
}

#[path = "single_leg_cli/dye_layers.rs"]
mod dye_layers;
