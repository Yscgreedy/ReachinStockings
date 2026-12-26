//! Opt-in correspondence for the subset of actual LOD0 source faces whose
//! three original roots survive an ordered LOD collapse replay unchanged.
//! Never use a matching post-collapse index triple or project a new chart.
use std::collections::BTreeSet;
use reachin_core::leg_override::LegSide;
use reachin_geometry::{FaceRetention, GeneratedMesh, GarmentVertex, RetainedLodReference};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use crate::{chart_reference::ChartSamples, regional_fit::verify_packed_selected_lod, static_assets::StaticAssets};

fn sha(bytes:&[u8])->String { Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect() }
fn uint(v:&Value)->Result<usize,String>{v.as_u64().and_then(|x|usize::try_from(x).ok()).ok_or("invalid generated chart index/count".into())}
fn unchanged_material(a:&GarmentVertex,b:&GarmentVertex)->bool{
    // Positions/normal/tangent may change due to distinct discrete LOD contact
    // solutions and normal recomputation. Identity depends on actual roots;
    // immutable material/skin coordinates must survive exactly.
    a.uv==b.uv && a.s_param==b.s_param && a.stretch==b.stretch && a.joints==b.joints && a.weights==b.weights
}
fn verify_prepared(raw:&GeneratedMesh,prepared:&GeneratedMesh)->Result<(),String>{
    if raw.indices.len()!=prepared.indices.len(){return Err("retained LOD raw/prepared corner count mismatch".into());}
    for (&r,&p) in raw.indices.iter().zip(&prepared.indices){
        let r=raw.vertices.get(r as usize).ok_or("invalid retained raw corner")?;
        let p=prepared.vertices.get(p as usize).ok_or("invalid retained prepared corner")?;
        if r.position!=p.position||r.normal!=p.normal||!unchanged_material(r,p){
            return Err("retained LOD tangent preparation changed corner order/attributes".into());
        }
    }
    Ok(())
}
fn verify_retention(raw0:&GeneratedMesh,raw:&GeneratedMesh,fates:&[FaceRetention])->Result<(),String>{
    if fates.len()!=raw0.tri_count(){return Err("actual LOD face fate count mismatch".into());}
    let output_faces=raw.indices.as_chunks::<3>().0;
    let mut seen=BTreeSet::new();
    let mut output_ordinal=0usize;
    for (i,fate) in fates.iter().enumerate(){
        match *fate {
            FaceRetention::Retained{output_triangle}=>{
                if output_triangle as usize!=output_ordinal||!seen.insert(output_triangle){return Err("actual retained face output order/ordinal mismatch".into());}
                let origin=raw0.indices.as_chunks::<3>().0[i];
                let dest=output_faces.get(output_ordinal).ok_or("actual retained output face missing")?;
                if origin[0]==origin[1]||origin[1]==origin[2]||origin[2]==origin[0]||dest[0]==dest[1]||dest[1]==dest[2]||dest[2]==dest[0]{
                    return Err("retained face has repeated corner identity".into());
                }
                for (&a,&b) in origin.iter().zip(dest){
                    let a=raw0.vertices.get(a as usize).ok_or("invalid LOD0 retained corner")?;
                    let b=raw.vertices.get(b as usize).ok_or("invalid retained LOD corner")?;
                    if !unchanged_material(a,b){return Err("retained root material or skin coordinates differ".into());}
                }
                output_ordinal+=1;
            }
            // Replacement is an output triangle but has no retained reference.
            FaceRetention::LostReplaced=>output_ordinal+=1,
            FaceRetention::LostCollapsed=>{},
        }
    }
    if output_ordinal!=raw.tri_count(){return Err("actual LOD face fate accounting mismatch".into());}
    Ok(())
}

fn copy_retained_corner(old:&Value,lod0_vertex:u32,output_vertex:u32)->Value{
    let mut corner=json!({"lod0_vertex":lod0_vertex,"output_vertex":output_vertex});
    corner["barycentric"]=old["barycentric"].clone();
    corner["sample"]=old["sample"].clone();
    corner
}

pub(crate) fn samples(compiled:&StaticAssets,retained:&RetainedLodReference,receipt:&ChartSamples,map:&[u8],glbs:[&[u8];3],side:LegSide)->Result<Vec<u8>,String>{
    // Reuse the same in-memory V1 Value that produced its archived bytes.
    // Parsing those decimal JSON tokens needlessly can round a float again.
    let source=receipt.value();
    let source_lod=&source["lods"][0];
    if source["version"]!=1||source_lod["status"]!="sparse_mapped"||source_lod["lod"]!=0
        ||source_lod["glb_sha256"]!=sha(glbs[0])||source["chart_map_sha256"]!=sha(map)||source["side"]!=json!(side){
        return Err("retained LOD reference disagrees with V1 chart/GLB/map".into());
    }
    let authored=source_lod["triangles"].as_array().ok_or("missing generated LOD0 chart triangles")?;
    if authored.len()!=uint(&source_lod["mapped_triangles"])?{return Err("V1 authored face count mismatch".into());}
    let raw0=&compiled.assets.lod0;
    let prepared0=compiled.lods[0].mesh();
    verify_prepared(raw0,prepared0)?;
    for (lod,bytes) in glbs.iter().enumerate(){
        let id=verify_packed_selected_lod(bytes,side,&compiled.skeleton,lod,compiled.lods[lod].mesh())?;
        for field in ["piece_id","product","body_asset","side"] {
            if id[field]!=source[field]{return Err(format!("retained LOD{lod} packed GLB identity mismatch"));}
        }
    }
    let mut lods=Vec::with_capacity(2);
    for (j,(raw,fates)) in [(&compiled.assets.lod1,&retained.lod1),(&compiled.assets.lod2,&retained.lod2)].into_iter().enumerate(){
        let lod=j+1;
        let prepared=compiled.lods[lod].mesh();
        verify_prepared(raw,prepared)?;
        verify_retention(raw0,raw,fates)?;
        let mut records=Vec::with_capacity(authored.len());
        let mut seen_lod0=BTreeSet::new();let mut seen_retained=BTreeSet::new();
        let mut lost_collapsed=0usize;let mut lost_replaced=0usize;
        for reference in authored{
            let source_face=uint(&reference["output_triangle"])?;
            if !seen_lod0.insert(source_face){return Err("duplicate V1 authored output triangle".into());}
            let fate=fates.get(source_face).ok_or("V1 authored triangle outside actual LOD0")?;
            let mut record=json!({"lod0_triangle":source_face,"source_triangle":reference["source_triangle"],"source_vertices":reference["source_vertices"]});
            match *fate{
                FaceRetention::LostCollapsed=>{record["status"]=json!("lost_collapsed");lost_collapsed+=1;}
                FaceRetention::LostReplaced=>{record["status"]=json!("lost_replaced");lost_replaced+=1;}
                FaceRetention::Retained{output_triangle}=>{
                    if !seen_retained.insert(output_triangle){return Err("duplicate retained authored output triangle".into());}
                    let ids=prepared.indices.as_chunks::<3>().0.get(output_triangle as usize).ok_or("retained prepared face missing")?;
                    let original_ids=prepared0.indices.as_chunks::<3>().0.get(source_face).ok_or("V1 prepared source triangle missing")?;
                    let old_corners=reference["corners"].as_array().ok_or("missing V1 chart corners")?;
                    if old_corners.len()!=3{return Err("invalid V1 chart corner count".into());}
                    let mut corners=Vec::with_capacity(3);
                    for (k,old) in old_corners.iter().enumerate(){
                        if uint(&old["output_vertex"])?!=original_ids[k] as usize {return Err("V1 chart corner index mismatch".into());}
                        // Clone the actual V1 address and barycentrics verbatim.
                        // No lookup, no new interpolation; never use altered UVs.
                        corners.push(copy_retained_corner(old,original_ids[k],ids[k]));
                    }
                    record["status"]=json!("retained");record["output_triangle"]=json!(output_triangle);record["corners"]=json!(corners);
                }
            }
            records.push(record);
        }
        let count=seen_retained.len();
        if count+lost_collapsed+lost_replaced!=authored.len(){return Err("retained authored source accounting mismatch".into());}
        lods.push(json!({"lod":lod,"file":compiled.lods[lod].filename,"glb_sha256":sha(glbs[lod]),
            "authored_lod0_triangles":authored.len(),"unprovided_lod0_triangles":source_lod["unprovided_triangles"],
            "total_triangles":raw.tri_count(),"retained_triangles":count,"lost_collapsed":lost_collapsed,"lost_replaced":lost_replaced,
            "unmapped_output_triangles":raw.tri_count()-count,"faces":records}));
    }
    serde_json::to_vec_pretty(&json!({"version":1,"meaning":"exact surviving original LOD0 triangle roots only; losses have no reference",
        "piece_id":source["piece_id"],"product":source["product"],"body_asset":source["body_asset"],"rest_pattern":source["rest_pattern"],
        "side":source["side"],"body_topology_sha256":source["body_topology_sha256"],"chart_map_sha256":sha(map),
        "chart_samples_sha256":sha(receipt.bytes()),"lod0_glb_sha256":sha(glbs[0]),"lods":lods})).map_err(|e|e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_corner_copies_tiny_f64_without_decimal_parse_roundtrip() {
        // This positive value is not stable under the default decimal parser
        // for the current serde_json dependency. Retention must not decode a
        // token merely to copy its already-computed V1 value.
        let tiny=3.374126747608873e-29_f64;
        let corner=json!({"output_vertex":3,"barycentric":[1.0,tiny,0.0],
            "sample":{"reference":{"address":{"needle":{"index":0,"fraction":tiny}}}}});
        let v1=ChartSamples::from_value(json!({"lods":[{"triangles":[{"corners":[corner]}]}]})).unwrap();
        let original=&v1.value()["lods"][0]["triangles"][0]["corners"][0];
        let copied=copy_retained_corner(original,3,19);
        let a=&original["sample"]["reference"]["address"]["needle"]["fraction"];
        let b=&copied["sample"]["reference"]["address"]["needle"]["fraction"];
        assert_eq!(a.as_f64().unwrap().to_bits(),tiny.to_bits());
        assert_eq!(b.as_f64().unwrap().to_bits(),tiny.to_bits());
        assert_eq!(copied["barycentric"][1].as_f64().unwrap().to_bits(),tiny.to_bits());
        let token=serde_json::to_string(&json!(tiny)).unwrap();
        assert!(std::str::from_utf8(v1.bytes()).unwrap().contains(&token));
        let retained_bytes=serde_json::to_vec_pretty(&copied).unwrap();
        assert!(std::str::from_utf8(&retained_bytes).unwrap().contains(&token));
        assert_eq!(serde_json::to_vec(&copied["sample"]).unwrap(),serde_json::to_vec(&original["sample"]).unwrap());
        assert_eq!(serde_json::to_vec(&copied["barycentric"]).unwrap(),serde_json::to_vec(&original["barycentric"]).unwrap());
    }
}
