use std::{fs, path::Path, process::Command, time::{SystemTime, UNIX_EPOCH}};
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, PatternType, PosePreset, Recipe,
    leg_override::{Donor, EditCommand, Field, FieldEdit, LegOutcome, LegOverrides, LegSide,
        LengthSpec, PatternSpec, PatternU, SideState, ToeSpec}, product::ProductDocument,
    wardrobe::{Scope, Wardrobe}};
use serde_json::Value;

fn root() -> std::path::PathBuf {
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("reachin-single-leg-{}-{id}", std::process::id()));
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
        assert!(bytes.chunks_exact(4).all(|v| f32::from_le_bytes(v.try_into().unwrap()).is_finite()));
    }
    for (j,w) in joints.chunks_exact(8).zip(weights.chunks_exact(16)) {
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
    assert!(n>0 && n%3==0 && indices.chunks_exact(4).all(|i| u32le(i)<count));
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
        let longitudinal = uv.chunks_exact(8).map(|uv| 1.0-f32::from_le_bytes(uv[4..8].try_into().unwrap()));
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
            for p in row.chunks_exact(4).filter(|p|p[3]>0) {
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
fn preview_source(path:&Path)->(Vec<[f64;3]>,Vec<[f64;3]>,Vec<[usize;3]>){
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
