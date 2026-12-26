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
