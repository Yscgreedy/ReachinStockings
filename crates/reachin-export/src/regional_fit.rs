//! Opt-in #218 readback of explicitly authored source-corner paths in one
//! actual #193 generated LOD0 bind mesh. No anatomical/UV path inference.
mod chart_gradient;
mod mesh;
use crate::{chart_reference::{ChartMap, unique_json}, single_leg::resolve_recipe};
use reachin_core::{
    BuiltinMannequin, CutType, fabric::{Fabric, Source}, leg_override::{LegOverrides,LegSide},
    mass_ledger::{self,Area,LedgerInput,Length,LengthUnit,Ratio}, product::AssetRef,
    regional_strain::{self,AreaSplit,Limits,MaterialAllocation,ReferenceInterval,RegionInput,SegmentInput},
    sizing::{Region,SizeChart}, stitch_chart::MappedSample, wardrobe::Wardrobe,
};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,HashSet},fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},sync::atomic::{AtomicU64,Ordering}};
use glam::DVec3;

/// Read back exact emitted GLB position and index streams against the prepared
/// mesh, using the same strict generated-body reader as the LOD0 consumer.
/// The existing read-only V1 regional-fit path still admits only LOD0.
pub(crate) fn verify_packed_selected_lod(bytes:&[u8],side:LegSide,expected:&reachin_body::Skeleton,lod:usize,
    prepared:&reachin_geometry::GeneratedMesh)->Result<Value,String>{
    let decoded=mesh::read_lod(bytes,side,expected,lod)?;
    if decoded.positions.len()!=prepared.vertices.len() || decoded.triangles.as_slice()!=prepared.indices.as_chunks::<3>().0
        || decoded.positions.iter().zip(&prepared.vertices).any(|(position,vertex)|position.map(f32::to_bits)!=vertex.position.map(f32::to_bits)) {
        return Err(format!("packed LOD{lod} position/index stream differs from prepared mesh"));
    }
    Ok(decoded.identity)
}

const VERSION:u32=1;
const MAX_JSON:usize=64*1024*1024;
const MAX_REQUEST:usize=4*1024*1024;
const MAX_GLB:usize=256*1024*1024;
const MAX_EDGES:usize=4096;
// Normalized chart tolerance, not a spatial weld or anatomical tolerance.
const CHART_TOL:f64=1e-10;

#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    piece_id:String,
    product:AssetRef,
    body_asset:AssetRef,
    rest_pattern:AssetRef,
    pub(crate) side:LegSide,
    body_topology_sha256:String,
    glb_sha256:String,
    chart_samples_sha256:String,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    output_triangle:u32,
    from_corner:u8,
    to_corner:u8,
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
struct Segment {
    reference:ReferenceInterval,
    axial:Vec<Edge>,
    projection_axis:[f64;3],
    #[serde(default)] hoop:Option<Vec<Edge>>,
    #[serde(default)] shear_cos:Option<Ratio>,
}
fn unknown_area()->AreaSplit { AreaSplit::Unknown }
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
struct RegionRequest {
    region:Region,
    #[serde(default)] reference_area:Option<Area>,
    #[serde(default="unknown_area")] area_split:AreaSplit,
    #[serde(default)] limits:Option<Limits>,
    #[serde(default)] segments:Vec<Segment>,
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialRequest {
    material_asset:AssetRef,
    ledger:LedgerInput,
    allocation:MaterialAllocation,
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version:u32,
    binding:Binding,
    size_chart:SizeChart,
    regions:[RegionRequest;6],
    #[serde(default)] chart_triangles:Option<Vec<chart_gradient::Selection>>,
    #[serde(default)] material:Option<MaterialRequest>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar {
    version:u32,piece_id:String,product:AssetRef,body_asset:AssetRef,rest_pattern:AssetRef,side:LegSide,
    body_topology_sha256:String,chart:Value,
    wardrobe_sha256:String,leg_overrides_sha256:String,chart_map_sha256:String,lods:[Value;3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredLod {
    lod:u32,file:String,glb_sha256:String,status:String,total_triangles:usize,mapped_triangles:usize,
    unprovided_triangles:usize,triangles:Vec<StoredTriangle>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredTriangle {
    output_triangle:u32,source_triangle:u32,source_vertices:[u32;3],corners:[StoredCorner;3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredCorner { output_vertex:u32,barycentric:[f64;3],sample:Value }

pub(crate) fn sha(bytes:&[u8])->String { Sha256::digest(bytes).iter().map(|v|format!("{v:02x}")).collect() }
fn check_sha(bytes:&[u8],expected:&str,label:&str)->Result<(),String>{
    if sha(bytes)!=expected { Err(format!("stale or invalid {label} SHA256")) } else {Ok(())}
}
pub(crate) fn bounded_read(path:&Path,limit:usize)->Result<Vec<u8>,String>{
    let m=fs::symlink_metadata(path).map_err(|e|format!("read {}: {e}",path.display()))?;
    if !m.file_type().is_file() || m.len()>limit as u64 {return Err(format!("not a bounded regular file: {}",path.display()));}
    let mut data=Vec::new();
    File::open(path).map_err(|e|e.to_string())?.take(limit as u64+1).read_to_end(&mut data).map_err(|e|e.to_string())?;
    if data.len()>limit {return Err("regional fit input exceeds limit".into());}
    Ok(data)
}
pub(crate) fn parse<T:serde::de::DeserializeOwned>(bytes:&[u8])->Result<T,String>{
    serde_json::from_value(unique_json(bytes)?).map_err(|e|e.to_string())
}
fn text(bytes:&[u8])->Result<&str,String>{std::str::from_utf8(bytes).map_err(|_|"invalid replay UTF-8".into())}
fn positive(v:f64)->Result<f64,String>{if v>0.&&v.is_normal(){Ok(v)}else{Err("nonpositive or unrepresentable path length".into())}}
fn close_chart(a:f64,b:f64)->bool{a.is_finite()&&b.is_finite()&&(a-b).abs()<=CHART_TOL}

// Fractions may differ by decimal JSON roundtrip at tiny floating precision.
// Integral coordinates, revisions, identities and all object keys remain exact.
// Only checked map-derived sample coordinates are consumed, not sidecar floats.
fn equivalent(expected:&Value,observed:&Value)->bool{
    match (expected,observed){
        (Value::Object(a),Value::Object(b))=>a.len()==b.len()&&a.iter().all(|(k,v)|b.get(k).is_some_and(|x|equivalent(v,x))),
        (Value::Array(a),Value::Array(b))=>a.len()==b.len()&&a.iter().zip(b).all(|(x,y)|equivalent(x,y)),
        (Value::Number(a),Value::Number(b)) if a.is_u64()=>a.as_u64()==b.as_u64(),
        (Value::Number(a),Value::Number(b)) if a.is_i64()=>a.as_i64()==b.as_i64(),
        (Value::Number(a),Value::Number(b))=>a.as_f64().zip(b.as_f64()).is_some_and(|(a,b)| (a-b).abs()<=CHART_TOL*a.abs().max(1.)),
        _=>expected==observed,
    }
}
fn id_set(v:&Value,bound:usize)->Result<HashSet<u32>,String>{
    let mut out=HashSet::new();
    for i in v.as_array().ok_or("missing selected source identity set")?{
        let i=i.as_u64().and_then(|i|u32::try_from(i).ok()).ok_or("invalid selected source identity")?;
        if i as usize>=bound || !out.insert(i){return Err("duplicate or out-of-range selected source identity".into());}
    }
    if out.is_empty(){return Err("empty selected source identity".into());}
    Ok(out)
}
fn binding_matches(value:&Value,b:&Binding)->bool{
    value["piece_id"]==b.piece_id && value["product"]==json!(b.product)
        && value["body_asset"]==json!(b.body_asset) && value["side"]==json!(b.side)
}

struct Package {
    map:ChartMap,
    mesh:mesh::Mesh,
    triangles:BTreeMap<u32,StoredTriangle>,
    wardrobe:Wardrobe,
    overrides:LegOverrides,
    material_template:AssetRef,
    sidecar:Sidecar,
    legacy_rest_length_mm:f64,
    cut:CutType,
}
impl Package {
    fn load(dir:&Path,b:&Binding)->Result<Self,String>{
        let read=|file:&str,limit|bounded_read(&dir.join(file),limit);
        let sb=read("chart_samples.json",MAX_JSON)?;
        check_sha(&sb,&b.chart_samples_sha256,"chart samples")?;
        let side:Sidecar=parse(&sb)?;
        if side.version!=VERSION || side.piece_id!=b.piece_id || side.product!=b.product || side.body_asset!=b.body_asset
            || side.rest_pattern!=b.rest_pattern || side.side!=b.side || side.body_topology_sha256!=b.body_topology_sha256 {
            return Err("foreign or stale chart package binding".into());
        }
        let lod:StoredLod=serde_json::from_value(side.lods[0].clone()).map_err(|e|e.to_string())?;
        if lod.lod!=0 || lod.file!="stocking_lod0.glb" || lod.status!="sparse_mapped" || lod.glb_sha256!=b.glb_sha256
            || lod.mapped_triangles!=lod.triangles.len() || lod.total_triangles.checked_sub(lod.mapped_triangles)!=Some(lod.unprovided_triangles)
            || lod.mapped_triangles==0 {return Err("invalid or stale LOD0 chart receipt".into());}
        for (i,other) in side.lods[1..].iter().enumerate(){
            if other["lod"]!=json!(i+1)||other["status"]!="unavailable_lod"||other["mapped_triangles"]!=0||other.get("triangles").is_some(){
                return Err("unsupported higher LOD reference receipt".into());
            }
        }
        let glb=read("stocking_lod0.glb",MAX_GLB)?;
        check_sha(&glb,&b.glb_sha256,"LOD0 GLB")?;
        let manifest=unique_json(&read("single_leg_manifest.json",MAX_JSON)?)?;
        if manifest["version"]!=1||!binding_matches(&manifest,b)||manifest["source_domain"]["side"]!=json!(b.side)
            || manifest["chart_reference"]!=json!({"input":"chart_map.json","samples":"chart_samples.json","lod0_only":true})
            || manifest["lods"][0]["lod"]!=0||manifest["lods"][0]["file"]!="stocking_lod0.glb"{return Err("inconsistent selected-leg manifest".into());}
        let wb=read("wardrobe.json",MAX_JSON)?;
        let ob=read("leg_overrides.json",MAX_JSON)?;
        let cb=read("chart_map.json",crate::chart_reference::MAX_CHART_MAP_BYTES)?;
        for (bytes,hash,label) in [(&wb,&side.wardrobe_sha256,"wardrobe"),(&ob,&side.leg_overrides_sha256,"overrides"),(&cb,&side.chart_map_sha256,"chart map")] {
            check_sha(bytes,hash,label)?;
        }
        let wardrobe=Wardrobe::from_json(text(&wb)?)?;
        let overrides=LegOverrides::from_json(text(&ob)?)?;
        let (active,recipe)=resolve_recipe(&wardrobe,&overrides)?;
        let piece=wardrobe.piece(&b.piece_id).ok_or("unresolved saved piece")?;
        let template=wardrobe.template(&piece.product).ok_or("unresolved saved product")?;
        if active!=b.side||overrides.input().piece_id!=b.piece_id||piece.product!=b.product||template.body.key!=b.body_asset
            ||template.rest_pattern.key!=b.rest_pattern||manifest["bundled_body"]!=recipe.pose.mannequin.id(){
            return Err("saved product/body/rest/side identity mismatch".into());
        }
        // The selected single-leg emitter loads this exact bundled source
        // and clones its calibrated bind skeleton. No arbitrary source load.
        if !recipe.uses_bundled_cc0()||!matches!(recipe.pose.mannequin,BuiltinMannequin::Cc0FemaleStandard|BuiltinMannequin::Cc0FemaleAthletic){
            return Err("unsupported saved non-bundled single-leg body".into());
        }
        let expected_body=reachin_body::BodySource::Bundled(recipe.pose.mannequin).load()?;
        let mesh=mesh::read(&glb,b.side,expected_body.skeleton())?;
        if !binding_matches(&mesh.identity,b)||mesh.triangles.len()!=lod.total_triangles
            ||mesh.identity["source_domain"]!="exclusive_bundled_neutral_bind_leg"||mesh.identity["bundled_body"]!=recipe.pose.mannequin.id(){
            return Err("LOD0 GLB does not belong to selected chart package".into());
        }
        if mesh::usize_field(&manifest["lods"][0]["export_vertices"])?!=mesh.positions.len()
            ||mesh::usize_field(&manifest["lods"][0]["export_triangles"])?!=mesh.triangles.len(){return Err("inconsistent selected-leg manifest".into());}
        let material_template=template.material.key.clone();
        let map=ChartMap::parse(text(&cb)?)?;
        map.validate_binding(piece,template,active)?;
        if !equivalent(&json!(map.checked_chart()),&side.chart){return Err("saved checked chart header mismatch".into());}
        let (vertices,indices)=mesh::body_topology(&read("body_preview.obj",MAX_JSON)?)?;
        let digest=map.check_replay_topology(vertices,&indices)?;
        if digest!=b.body_topology_sha256||mesh::usize_field(&manifest["body_preview"]["vertices"])?!=vertices
            ||mesh::usize_field(&manifest["body_preview"]["triangles"])?!=indices.len()/3||manifest["body_preview"]["full_reference"]!=true {
            return Err("saved full source body topology mismatch".into());
        }
        let selected_faces=id_set(&manifest["source_domain"]["body_triangle_ids"],indices.len()/3)?;
        let selected_vertices=id_set(&manifest["source_domain"]["body_vertex_ids"],vertices)?;
        let mut triangles=BTreeMap::new();
        let mut seen=HashSet::new();
        for t in lod.triangles {
            if !selected_faces.contains(&t.source_triangle)||t.source_vertices.iter().any(|v|!selected_vertices.contains(v)) {
                return Err("foreign chart source face or vertex".into());
            }
            map.check_replay_face(t.source_triangle,t.source_vertices)?;
            seen.insert(t.source_triangle);
            let out=mesh.triangles.get(t.output_triangle as usize).ok_or("mapped output triangle out of range")?;
            for (corner,&v) in t.corners.iter().zip(out){
                if corner.output_vertex!=v||corner.barycentric.iter().any(|x|!(0.0..=1.0).contains(x))
                    ||(corner.barycentric.iter().sum::<f64>()-1.).abs()>1e-12 {
                    return Err("mapped output corner order or barycentric support mismatch".into());
                }
            }
            if triangles.insert(t.output_triangle,t).is_some(){return Err("duplicate mapped output triangle".into());}
        }
        if seen.len()!=map.authored_face_count(){return Err("missing authored source face in saved chart receipt".into());}
        Ok(Self{map,mesh,triangles,wardrobe,overrides,material_template,sidecar:side,
            legacy_rest_length_mm:recipe.industrial.relaxed_length_mm,cut:recipe.silhouette.cut_type})
    }

    fn corner(&self,triangle:u32,corner:u8)->Result<Point,String>{
        let t=self.triangles.get(&triangle).ok_or("unmapped or invalid path output triangle")?;
        let c=t.corners.get(usize::from(corner)).ok_or("invalid path corner ordinal")?;
        // Recompute from the archived checked map and original authored-face
        // barycentric support. Do not use render UV or guess the source.
        let sample=self.map.replay_sample(t.source_triangle,t.source_vertices,c.barycentric)?;
        if !equivalent(&json!(sample),&c.sample){return Err("saved stitch sample does not replay from authored source".into());}
        let mut support:Vec<_>=t.source_vertices.into_iter().zip(c.barycentric).filter(|(_,w)|*w>0.)
            .map(|(id,w)|(id,w.to_bits())).collect();
        support.sort_unstable();
        let position=*self.mesh.positions.get(c.output_vertex as usize).ok_or("mapped output corner out of range")?;
        Ok(Point{vertex:c.output_vertex,position,support,sample})
    }
}

struct Point {
    vertex:u32,
    position:[f32;3],
    support:Vec<(u32,u64)>,
    sample:MappedSample,
}
impl Point {
    fn pos(&self)->DVec3{DVec3::from_array(self.position.map(f64::from))}
    fn alias(&self)->(Vec<(u32,u64)>,[u32;3]){(self.support.clone(),self.position.map(f32::to_bits))}
    fn same_point(&self,b:&Self)->bool{self.vertex==b.vertex || self.alias()==b.alias()}
    fn lifted_delta(&self,b:&Self)->f64{
        let a=&self.sample.reference;let b=&b.sample.reference;
        let n=i64::from(a.address.needle_count);
        let whole=(i64::from(b.u_winding)-i64::from(a.u_winding))*n
            +i64::from(b.address.needle.index)-i64::from(a.address.needle.index);
        (whole as f64+b.address.needle.fraction-a.address.needle.fraction)/n as f64
    }
    fn v(&self)->f64{self.sample.canonical_uv[1]}
    fn same_reference(&self,b:&Self)->bool{close_chart(self.lifted_delta(b),0.)&&close_chart(self.v(),b.v())}
    fn receipt(&self)->Value{
        let support:Vec<_>=self.support.iter().map(|(vertex,w)|json!({"source_vertex":vertex,"weight":f64::from_bits(*w)})).collect();
        json!({"output_vertex":self.vertex,"position_m":self.position,"source_support":support,"checked_stitch_sample":self.sample})
    }
}
struct PathObservation {points:Vec<Point>,arc_mm:f64}
fn path(package:&Package,edges:&[Edge])->Result<PathObservation,String>{
    if edges.is_empty()||edges.len()>MAX_EDGES{return Err("path needs a bounded nonempty explicit edge list".into());}
    let mut points=Vec::<Point>::with_capacity(edges.len()+1);
    let mut arc=0.;
    for edge in edges {
        if edge.from_corner==edge.to_corner{return Err("path edge repeats corner".into());}
        let a=package.corner(edge.output_triangle,edge.from_corner)?;
        let b=package.corner(edge.output_triangle,edge.to_corner)?;
        if a.same_point(&b){return Err("path edge repeats source/output point".into());}
        let length=positive((b.pos()-a.pos()).length())?;
        if let Some(previous)=points.last(){
            if !previous.same_point(&a)||!previous.same_reference(&a){return Err("noncontiguous source/output path or inconsistent shared chart lift".into());}
        }else{points.push(a);}
        points.push(b);
        arc=positive(arc+length)?;
    }
    Ok(PathObservation{points,arc_mm:positive(arc*1000.)?})
}
fn simple(points:&[Point])->bool{
    let mut ids=HashSet::new();let mut aliases=HashSet::new();
    points.iter().all(|p|ids.insert(p.vertex)&&aliases.insert(p.alias()))
}
fn axis(v:[f64;3])->Result<DVec3,String>{
    let axis=DVec3::from_array(v);let n=axis.length();
    if !n.is_finite()||(n-1.).abs()>1e-12{return Err("projection axis must be a finite unit vector".into());}
    Ok(axis/n)
}
fn projected(observation:&PathObservation,axis:DVec3)->Result<f64,String>{
    let p=observation.points.windows(2).map(|w|(w[1].pos()-w[0].pos()).dot(axis).abs()).sum::<f64>()*1000.;
    if !p.is_finite()||p>observation.arc_mm{return Err("unrepresentable projection of generated arc".into());}
    Ok(p)
}
fn classify_hoop(points:&[Point],reference:ReferenceInterval,length_mm:f64)->&'static str{
    let first=&points[0];let last=points.last().unwrap();
    let delta=first.lifted_delta(last);
    if !first.same_point(last){"not_closed"}
    else if points.len()<4||!simple(&points[..points.len()-1]){"not_simple"}
    else if points.iter().any(|p|!close_chart(p.v(),first.v())){"nonconstant_course"}
    else if !close_chart(delta.abs(),1.)||points.windows(2).any(|w|w[0].lifted_delta(&w[1])*delta<=0.){"not_one_monotone_turn"}
    else {
        let local=first.v()*length_mm;
        if local<reference.start_mm||local>reference.end_mm{"outside_reference_interval"}else{"complete_simple_chart_loop"}
    }
}
fn hoop_observation(package:&Package,edges:&[Edge],reference:ReferenceInterval)->Result<(Option<f64>,Value),String>{
    let obs=path(package,edges)?;
    let points=&obs.points;
    let delta=points[0].lifted_delta(points.last().unwrap());
    let reason=classify_hoop(points,reference,package.map.checked_chart().rest().dimensions.length_mm);
    let valid=reason=="complete_simple_chart_loop";
    Ok((valid.then_some(obs.arc_mm),json!({"status":if valid{"measured_on_generated_glb"}else{"unknown"},"reason":reason,
        "edges":edges,"points":points.iter().map(Point::receipt).collect::<Vec<_>>(),"turns":delta,"hoop_surface_mm":valid.then_some(obs.arc_mm)})))
}

fn derive(request:&Request,package:&Package,request_sha:String)->Result<(Value,regional_strain::Report),String>{
    let b=&request.binding;
    let chart=package.map.checked_chart();let rest=chart.rest();
    let sized=request.size_chart.input().sizes.iter().find(|s|s.key==b.rest_pattern).ok_or("size chart lacks exact bound rest pattern")?;
    if !sized.data.regions.contains(&rest){return Err("size chart rest region/counts differ from the authored source chart".into());}
    if !request.size_chart.input().body_table.data.bodies.iter().any(|x|x.key==b.body_asset){return Err("size chart lacks exact bound body".into());}
    let mut regions=Vec::new();let mut observations=Vec::new();let mut num_segments=0usize;
    for (i,(r,sized_region)) in request.regions.iter().zip(sized.data.regions).enumerate(){
        if r.region!=sized_region.dimensions.region{return Err("regional request is not in selected rest size order".into());}
        if !r.segments.is_empty()&&r.region!=rest.dimensions.region{return Err("no authored chart for requested region".into());}
        let mut segments=Vec::new();
        for s in &r.segments {
            num_segments+=1;if num_segments>256{return Err("too many regional path segments".into());}
            let l=positive(rest.dimensions.length_mm)?;
            if !s.reference.start_mm.is_finite()||!s.reference.end_mm.is_finite()||s.reference.start_mm<0.||s.reference.end_mm>l||s.reference.end_mm<=s.reference.start_mm{
                return Err("invalid declared reference path interval".into());
            }
            let observed=path(package,&s.axial)?;let first=&observed.points[0];let last=observed.points.last().unwrap();
            if !simple(&observed.points)||observed.points.iter().any(|p|!close_chart(first.lifted_delta(p),0.))
                ||observed.points.windows(2).any(|w|w[1].v()<=w[0].v())
                ||!close_chart(first.v(),s.reference.start_mm/l)||!close_chart(last.v(),s.reference.end_mm/l){
                return Err("axial path is not a simple constant-U increasing declared reference interval".into());
            }
            let normalized=axis(s.projection_axis)?;
            let projected=projected(&observed,normalized)?;
            let (hoop,hoop_report)=match &s.hoop {
                Some(edges)=>hoop_observation(package,edges,s.reference)?,
                None=>(None,json!({"status":"unknown","reason":"not_supplied"})),
            };
            let length=|v|Length{value:v,unit:LengthUnit::Mm,source:Source::Nominal};
            segments.push(SegmentInput{reference:s.reference,source:Source::Nominal,axial_surface:Some(length(observed.arc_mm)),
                hoop_surface:hoop.map(length),projected_axial:Some(length(projected)),shear_cos:s.shear_cos});
            observations.push(json!({"region":r.region,"region_index":i,"reference":s.reference,"axial_edges":s.axial,
                "axial_points":observed.points.iter().map(Point::receipt).collect::<Vec<_>>(),
                "axial_surface_mm":observed.arc_mm,"projected_axial_mm":projected,"projection_axis_declared":s.projection_axis,
                "projection_axis_used":normalized.to_array(),"measurement":"measured_on_generated_glb_bind_mesh_not_physical",
                "hoop":hoop_report,"shear_source":if s.shear_cos.is_some(){"explicit_caller"}else{"unknown"}}));
        }
        regions.push(RegionInput{region:r.region,reference_area:r.reference_area,area_split:r.area_split,segments,limits:r.limits});
    }
    if num_segments==0{return Err("regional fit requires at least one actual authored axial path".into());}
    let mut material=None;
    let mut allocation=MaterialAllocation::Unknown;
    if let Some(m)=&request.material {
        let template=package.wardrobe.template(&b.product).ok_or("missing saved material product")?;
        if m.material_asset!=package.material_template||m.material_asset!=template.material.key{return Err("foreign material asset for selected reference domain".into());}
        let fabric=Fabric::try_from(template.material.data.fabric_uses()?)?;
        material=Some(mass_ledger::evaluate(&fabric,&m.ledger)?);
        allocation=m.allocation.clone();
    }
    let report=regional_strain::evaluate(&request.size_chart,&regional_strain::Input{version:regional_strain::VERSION,
        size:b.rest_pattern.clone(),body:b.body_asset.clone(),regions:regions.try_into().map_err(|_|"expected six reference regions")?,material:allocation},material.as_ref())?;
    let mut value=json!({"version":VERSION,"binding":b,"request_sha256":request_sha,
        "source_hashes":{"wardrobe_sha256":package.sidecar.wardrobe_sha256,"leg_overrides_sha256":package.sidecar.leg_overrides_sha256,
            "chart_map_sha256":package.sidecar.chart_map_sha256},"material_asset":request.material.as_ref().map(|m|&m.material_asset),
        "scope":"authored reference paths on actual selected generated LOD0 bind mesh, not physical fit or measured body",
        "projection":"sum of absolute edge projections onto supplied unit axis, not end-to-end displacement",
        "chart_coordinate_tolerance":CHART_TOL,"observations":observations,"regional":report});
    if let Some(selections)=&request.chart_triangles {
        let gradients=selections.iter().map(|selection|chart_gradient::observe(package,selection))
            .collect::<Result<Vec<_>,_>>()?;
        value["chart_gradients"]=json!(gradients);
    }
    Ok((value,report))
}

// Publish only a complete, synced, same-directory temporary file. The final
// hard link is atomic no-clobber on supported filesystems; no rename or
// partial-write fallback. The caller must use a trusted output directory.
struct OwnTemp(PathBuf);
impl Drop for OwnTemp {fn drop(&mut self){let _=fs::remove_file(&self.0);}}
static TEMP_ID:AtomicU64=AtomicU64::new(0);
pub(crate) fn publish_with(out:&Path,write:impl FnOnce(&mut File)->std::io::Result<()>)->Result<(),String>{
    if out.file_name().is_none(){return Err("regional fit output must name a file".into());}
    match fs::symlink_metadata(out){
        Ok(_)=>return Err("regional fit output already exists".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(format!("inspect regional fit output: {e}")),
    }
    let dir=out.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut created=None;
    for _ in 0..32{
        let id=TEMP_ID.fetch_add(1,Ordering::Relaxed);
        let path=dir.join(format!(".reachin-regional-fit-{}-{id}.tmp",std::process::id()));
        if path.file_name()==out.file_name(){continue;}
        match OpenOptions::new().write(true).create_new(true).open(&path){
            Ok(file)=>{created=Some((OwnTemp(path),file));break;},
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,
            Err(e)=>return Err(format!("create exclusive regional fit temporary: {e}")),
        }
    }
    let (temporary,mut file)=created.ok_or("could not allocate an exclusive regional fit temporary")?;
    let result=write(&mut file).and_then(|_|file.sync_all());
    // Close before cleanup or linking, including Windows failure paths.
    drop(file);
    result.map_err(|e|format!("write complete regional fit report: {e}"))?;
    fs::hard_link(&temporary.0,out).map_err(|e|format!("publish exclusive complete regional fit (same-directory hard link required): {e}"))
}

/// Only freshly verified package data crosses this internal boundary. A saved
/// report supplied by a caller cannot substitute for the actual packed mesh.
pub(crate) struct VerifiedFit {
    pub(crate) wardrobe:Wardrobe,
    pub(crate) overrides:LegOverrides,
    pub(crate) value:Value,
    pub(crate) regional:regional_strain::Report,
    pub(crate) binding:Binding,
    pub(crate) request_sha256:String,
    pub(crate) size_chart:SizeChart,
    pub(crate) legacy_rest_length_mm:f64,
    pub(crate) cut:CutType,
}
pub(crate) fn verified_fit(package:&Path,input:&Path)->Result<VerifiedFit,String>{
    let raw=bounded_read(input,MAX_REQUEST)?;
    let request:Request=parse(&raw)?;
    if request.version!=VERSION{return Err("unsupported regional fit request version".into());}
    if let Some(triangles)=&request.chart_triangles {
        if triangles.is_empty()||triangles.len()>chart_gradient::MAX_TRIANGLES {
            return Err("chart gradient requires 1..=256 selected triangles".into());
        }
        let mut seen=HashSet::new();
        if triangles.iter().any(|triangle|!seen.insert(triangle.output_triangle)) {
            return Err("duplicate chart gradient output triangle".into());
        }
    }
    let package=Package::load(package,&request.binding)?;
    let request_sha256=sha(&raw);
    let (value,regional)=derive(&request,&package,request_sha256.clone())?;
    Ok(VerifiedFit{wardrobe:package.wardrobe,overrides:package.overrides,value,regional,binding:request.binding,request_sha256,size_chart:request.size_chart,
        legacy_rest_length_mm:package.legacy_rest_length_mm,cut:package.cut})
}
pub(crate) fn publish_json(out:&Path,value:&Value)->Result<(),String>{
    let bytes=serde_json::to_vec_pretty(value).map_err(|e|e.to_string())?;
    publish_with(out,|file|file.write_all(&bytes))
}
/// Read only the fixed generated replay package files. Invalid input cannot
/// create an output; successful output is exclusive and never changes the GLB.
pub fn write_report(package:&Path,input:&Path,out:&Path)->Result<(),String>{
    let fit=verified_fit(package,input)?;
    publish_json(out,&fit.value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::{sizing::{Dimensions,RestRegion},stitch_chart::{ChartIdentity,CourseEnd,IndexFraction,StitchChart}};
    use std::num::NonZeroU32;
    fn point(id:u32,source:u32,position:[f32;3],needle:i64,course:u32)->Point{
        let chart=StitchChart::try_new(ChartIdentity{piece_id:"test".into(),side:LegSide::Left,chart_id:"synthetic".into(),region:Region::Calf,mapping_version:1},
            AssetRef{id:"rest".into(),revision:1},RestRegion{dimensions:Dimensions{region:Region::Calf,start_mm:0.,length_mm:300.,circumference_mm:200.},
                needles:NonZeroU32::new(100).unwrap(),courses:NonZeroU32::new(300).unwrap()},CourseEnd::Closed).unwrap();
        let r=chart.from_indices(needle,0.,IndexFraction{index:course,fraction:0.}).unwrap();
        Point{vertex:id,position,support:vec![(source,1_f64.to_bits())],sample:chart.project(&r).unwrap()}
    }
    #[test]
    fn chart_gradient_uses_supplied_seam_lift_without_shortest_path_inference(){
        let origin=point(0,10,[0.,0.,0.],99,100);
        let above=point(1,11,[1.,0.,0.],101,100);
        let forward=point(2,12,[0.,1.,0.],99,103);
        let edges=chart_gradient::chart_edges(&[origin,above,forward],200.,300.).unwrap();
        assert!((edges[0][0]-0.004).abs()<1e-12);
        assert!((edges[1][1]-0.003).abs()<1e-12);
        let origin=point(0,10,[0.,0.,0.],99,100);
        let below=point(1,11,[1.,0.,0.],1,100);
        let forward=point(2,12,[0.,1.,0.],99,103);
        let edges=chart_gradient::chart_edges(&[origin,below,forward],200.,300.).unwrap();
        assert!((edges[0][0]+0.196).abs()<1e-12);
        let origin=point(0,10,[0.,0.,0.],99,100);
        let alias=point(1,11,[1.,0.,0.],199,100);
        let forward=point(2,12,[0.,1.,0.],99,103);
        assert!(chart_gradient::chart_edges(&[origin,alias,forward],200.,300.).is_err());
    }
    #[test]
    fn hoop_requires_a_simple_full_signed_lifted_turn_and_exact_source_closure(){
        let at=ReferenceInterval{start_mm:100.,end_mm:200.};
        for sign in [-1,1]{
            let mut points=[point(0,10,[0.,0.,0.],0,150),point(1,11,[1.,0.,0.],sign*25,150),
                point(2,12,[1.,0.,1.],sign*50,150),point(3,13,[0.,0.,1.],sign*75,150),
                point(4,10,[0.,0.,0.],sign*100,150)];
            assert_eq!(classify_hoop(&points,at,300.),"complete_simple_chart_loop");
            assert_eq!(classify_hoop(&points[..4],at,300.),"not_closed");
            assert_eq!(classify_hoop(&points,ReferenceInterval{start_mm:0.,end_mm:100.},300.),"outside_reference_interval");
            points[4]=point(4,99,[0.,0.,0.],sign*100,150);
            assert_eq!(classify_hoop(&points,at,300.),"not_closed"); // No positional weld.
            points[4]=point(4,10,[0.,0.,0.],sign*200,150);
            assert_eq!(classify_hoop(&points,at,300.),"not_one_monotone_turn");
            points[4]=point(4,10,[0.,0.,0.],sign*100,150);
            points[2]=point(2,12,[1.,0.,1.],sign*50,151);
            assert_eq!(classify_hoop(&points,at,300.),"nonconstant_course");
            points[2]=point(5,11,[1.,0.,0.],sign*50,150);
            assert_eq!(classify_hoop(&points,at,300.),"not_simple");
        }
    }
    #[test]
    fn complete_exclusive_publication_rejects_collision_and_cleans_failed_write(){
        use std::time::{SystemTime,UNIX_EPOCH};
        let dir=std::env::temp_dir().join(format!("reachin-regional-publish-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        let out=dir.join("report.json");
        let failed=publish_with(&out,|f|{f.write_all(b"partial")?;Err(std::io::Error::other("injected write failure"))});
        assert!(failed.is_err()&&!out.exists());assert_eq!(fs::read_dir(&dir).unwrap().count(),0);
        publish_with(&out,|f|f.write_all(b"complete report")).unwrap();
        assert_eq!(fs::read(&out).unwrap().as_slice(),b"complete report");assert_eq!(fs::read_dir(&dir).unwrap().count(),1);
        assert!(publish_with(&out,|_|panic!("writer should not be called for existing target")).is_err());
        assert_eq!(fs::read(&out).unwrap().as_slice(),b"complete report");
        let race=dir.join("racing-target.json");
        assert!(publish_with(&race,|f|{f.write_all(b"complete alternative")?;fs::write(&race,b"racing sentinel")}).is_err());
        assert_eq!(fs::read(&race).unwrap().as_slice(),b"racing sentinel");assert_eq!(fs::read_dir(&dir).unwrap().count(),2);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn exact_source_alias_and_projection_are_distinct_from_nearby_points(){
        let a=point(0,1,[0.,0.,0.],0,0);
        let same=point(7,1,[0.,0.,0.],0,0);
        let wrong=point(7,2,[0.,0.,0.],0,0);
        let nearby=point(8,1,[f32::EPSILON,0.,0.],0,0);
        assert!(a.same_point(&same)&&a.same_reference(&same));
        assert!(!a.same_point(&wrong)&&!a.same_point(&nearby));
        let observation=PathObservation{points:vec![a,point(1,2,[3.,4.,0.],0,220)],arc_mm:5000.};
        assert_eq!(projected(&observation,axis([0.,1.,0.]).unwrap()).unwrap(),4000.);
        assert!(axis([0.,2.,0.]).is_err());
    }
}
