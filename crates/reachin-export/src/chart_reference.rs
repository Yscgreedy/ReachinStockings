//! Checked sparse authored chart join to actual selected-leg LOD0 face corners.
//! No render-UV inference, physical region fitting or higher-LOD guess.
use std::{collections::{BTreeMap, BTreeSet}, fmt, num::NonZeroU32};
use reachin_core::{
    leg_override::LegSide,
    product::{AssetRef, ProductDocument},
    sizing::{Dimensions, Region, RestRegion},
    stitch_chart::{ChartIdentity, CourseEnd, IndexFraction, MappedSample, PatchKind, StitchAddress, StitchChart, TriangleReference, UParity},
    wardrobe::Piece,
};
use reachin_geometry::{GeneratedMesh, SourceFaceReference};
use serde::{Deserialize, Deserializer, de::{self, MapAccess, SeqAccess, Visitor}};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const MAX_CHART_MAP_BYTES: usize = 2 * 1024 * 1024;
const MAX_AUTHORED_FACES: usize = 8192;
const DOMAIN: &[u8] = b"reachin-body-topology-v1\0";

// serde_json::Value alone silently overwrites duplicate keys. Reject them at
// every object depth, then validate exact expected keys/shape below.
struct UniqueValue(Value);
impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Unique;
        impl<'de> Visitor<'de> for Unique {
            type Value = UniqueValue;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("JSON with unique object keys") }
            fn visit_bool<E:de::Error>(self, v:bool)->Result<Self::Value,E>{ Ok(UniqueValue(json!(v))) }
            fn visit_i64<E:de::Error>(self, v:i64)->Result<Self::Value,E>{ Ok(UniqueValue(json!(v))) }
            fn visit_u64<E:de::Error>(self, v:u64)->Result<Self::Value,E>{ Ok(UniqueValue(json!(v))) }
            fn visit_f64<E:de::Error>(self, v:f64)->Result<Self::Value,E>{
                serde_json::Number::from_f64(v).map(|n|UniqueValue(Value::Number(n))).ok_or_else(||E::custom("non-finite number"))
            }
            fn visit_str<E:de::Error>(self, v:&str)->Result<Self::Value,E>{ Ok(UniqueValue(json!(v))) }
            fn visit_string<E:de::Error>(self, v:String)->Result<Self::Value,E>{ Ok(UniqueValue(Value::String(v))) }
            fn visit_unit<E:de::Error>(self)->Result<Self::Value,E>{ Ok(UniqueValue(Value::Null)) }
            fn visit_seq<A:SeqAccess<'de>>(self, mut seq:A)->Result<Self::Value,A::Error>{
                let mut values=Vec::new();
                while let Some(UniqueValue(value))=seq.next_element()? { values.push(value); }
                Ok(UniqueValue(Value::Array(values)))
            }
            fn visit_map<A:MapAccess<'de>>(self, mut map:A)->Result<Self::Value,A::Error>{
                let mut values=Map::new();
                while let Some((key,UniqueValue(value)))=map.next_entry::<String,UniqueValue>()? {
                    if values.insert(key.clone(),value).is_some() { return Err(de::Error::custom(format!("duplicate chart map key {key}"))); }
                }
                Ok(UniqueValue(Value::Object(values)))
            }
        }
        de.deserialize_any(Unique)
    }
}
/// Same duplicate-key check for replay packages; no new chart input format.
pub(crate) fn unique_json(bytes:&[u8])->Result<Value,String>{
    serde_json::from_slice::<UniqueValue>(bytes).map(|v|v.0).map_err(|e|e.to_string())
}
fn object<'a>(v:&'a Value, fields:&[&str])->Result<&'a Map<String,Value>,String>{
    let map=v.as_object().ok_or("chart map requires object records")?;
    if map.len()!=fields.len() || fields.iter().any(|&key|!map.contains_key(key)) {
        return Err(format!("chart map object expected exactly {fields:?}"));
    }
    Ok(map)
}
fn array3(v:&Value)->Result<&[Value;3],String>{
    v.as_array().and_then(|a|a.as_slice().try_into().ok()).ok_or("chart map requires three ordered entries".into())
}
fn string(v:&Value)->Result<&str,String>{ v.as_str().ok_or("chart map requires string identifiers".into()) }
fn u32_value(v:&Value)->Result<u32,String>{ v.as_u64().and_then(|i|u32::try_from(i).ok()).ok_or("chart map requires u32".into()) }
fn number(v:&Value)->Result<f64,String>{ v.as_f64().filter(|x|x.is_finite()).ok_or("chart map requires finite number".into()) }
fn asset(v:&Value)->Result<AssetRef,String>{
    let v=object(v,&["id","revision"])?;
    Ok(AssetRef{id:string(&v["id"])?.into(),revision:u32_value(&v["revision"])?})
}
fn leg(v:&Value)->Result<LegSide,String>{ match string(v)? { "left"=>Ok(LegSide::Left),"right"=>Ok(LegSide::Right),_=>Err("invalid chart side".into()) } }
fn region(v:&Value)->Result<Region,String>{ match string(v)? {
    "foot"=>Ok(Region::Foot),"ankle"=>Ok(Region::Ankle),"calf"=>Ok(Region::Calf),"knee"=>Ok(Region::Knee),"shaft"=>Ok(Region::Shaft),"cuff"=>Ok(Region::Cuff),_=>Err("invalid chart region".into())
} }
fn index_fraction(v:&Value)->Result<IndexFraction,String>{
    let v=object(v,&["index","fraction"])?;
    Ok(IndexFraction{index:u32_value(&v["index"])?,fraction:number(&v["fraction"])?})
}

struct AuthoredFace {
    source_vertices: [u32;3],
    reference: TriangleReference,
}
/// Orientation of the supplied material chart, using the same local lifted
/// coordinate deltas as StitchChart::lookup. The chart has already checked
/// the triangle for negative/zero dimensions and degeneracy.
fn chart_orientation(reference:&TriangleReference,rest:RestRegion)->i8{
    let corners=&reference.corners;
    let whole=|i:usize|i64::from(corners[i].u_winding)*i64::from(rest.needles.get())+i64::from(corners[i].address.needle.index);
    let delta=|i:usize|[
        ((whole(i)-whole(0)) as f64 + (corners[i].address.needle.fraction-corners[0].address.needle.fraction))/f64::from(rest.needles.get()),
        ((i64::from(corners[i].address.course.index)-i64::from(corners[0].address.course.index)) as f64 + (corners[i].address.course.fraction-corners[0].address.course.fraction))/f64::from(rest.courses.get()),
    ];
    let (a,b)=(delta(1),delta(2));
    if a[0]*b[1]-a[1]*b[0]>0.0 {1}else{-1}
}
struct EdgeWitness {
    winding_delta:i64,
    third_side:i8,
    uses:u8,
}
/// The V1 receipt's original in-memory values and their exact serialized
/// bytes stay together. Consumers inside this export must never decode the
/// serialized receipt to obtain an already-computed floating-point address.
pub(crate) struct ChartSamples {
    value: Value,
    bytes: Vec<u8>,
}
impl ChartSamples {
    pub(crate) fn from_value(value:Value)->Result<Self,String>{
        let bytes=serde_json::to_vec_pretty(&value).map_err(|e|e.to_string())?;
        Ok(Self{value,bytes})
    }
    pub(crate) fn value(&self)->&Value{&self.value}
    pub(crate) fn bytes(&self)->&[u8]{&self.bytes}
    pub(crate) fn into_bytes(self)->Vec<u8>{self.bytes}
}

pub(crate) struct ChartMap {
    input: Vec<u8>,
    product: AssetRef,
    body_asset: AssetRef,
    rest_pattern: AssetRef,
    body_topology_sha256: String,
    chart: StitchChart,
    faces: BTreeMap<u32,AuthoredFace>,
}
impl ChartMap {
    pub(crate) fn parse(text:&str)->Result<Self,String>{
        if text.len()>MAX_CHART_MAP_BYTES { return Err("chart map exceeds input byte limit".into()); }
        let UniqueValue(input)=serde_json::from_str::<UniqueValue>(text).map_err(|e|e.to_string())?;
        let doc=object(&input,&["version","piece_id","product","body_asset","rest_pattern","side","body_topology_sha256","chart","faces"])?;
        if u32_value(&doc["version"])?!=1 { return Err("unsupported chart map version".into()); }
        let product=asset(&doc["product"])?;
        let body_asset=asset(&doc["body_asset"])?;
        let rest_pattern=asset(&doc["rest_pattern"])?;
        let body_topology_sha256=string(&doc["body_topology_sha256"])?.to_owned();
        if body_topology_sha256.len()!=64 || !body_topology_sha256.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) {
            return Err("invalid lowercase source topology SHA256".into());
        }
        let c=object(&doc["chart"],&["chart_id","mapping_version","region","course_end","start_mm","length_mm","circumference_mm","needle_count","course_count"])?;
        let region=region(&c["region"])?;
        let identity=ChartIdentity{piece_id:string(&doc["piece_id"])?.into(),side:leg(&doc["side"])?,
            chart_id:string(&c["chart_id"])?.into(),region,mapping_version:u32_value(&c["mapping_version"])?};
        let rest=RestRegion{dimensions:Dimensions{region,start_mm:number(&c["start_mm"])?,length_mm:number(&c["length_mm"])?,circumference_mm:number(&c["circumference_mm"])?},
            needles:NonZeroU32::new(u32_value(&c["needle_count"])?).ok_or("zero needle count")?,courses:NonZeroU32::new(u32_value(&c["course_count"])?).ok_or("zero course count")?};
        let course_end=match string(&c["course_end"])? {"half_open"=>CourseEnd::HalfOpen,"closed"=>CourseEnd::Closed,_=>return Err("invalid course endpoint policy".into())};
        let chart=StitchChart::try_new(identity,rest_pattern.clone(),rest,course_end).map_err(|e|format!("invalid authored chart: {e:?}"))?;
        let raw_faces=doc["faces"].as_array().ok_or("chart map faces must be an array")?;
        if raw_faces.is_empty() || raw_faces.len()>MAX_AUTHORED_FACES { return Err("chart map requires a bounded nonempty sparse face list".into()); }
        let mut faces=BTreeMap::new();
        let mut vertex_addresses=BTreeMap::<u32,StitchAddress>::new();
        let mut edge_windings=BTreeMap::<(u32,u32),EdgeWitness>::new();
        for raw in raw_faces {
            let f=object(raw,&["source_triangle","source_vertices","corners"])?;
            let ti=u32_value(&f["source_triangle"])?;
            if faces.contains_key(&ti) {return Err(format!("duplicate authored source triangle {ti}"));}
            let [a,b,c]=array3(&f["source_vertices"])?;
            let source_vertices=[u32_value(a)?,u32_value(b)?,u32_value(c)?];
            if source_vertices[0]==source_vertices[1] || source_vertices[0]==source_vertices[2] || source_vertices[1]==source_vertices[2] { return Err("duplicate source vertex in authored face".into()); }
            let mut corners=Vec::new();
            for v in array3(&f["corners"])? {
                let v=object(v,&["needle","course","u_winding"])?;
                let needle=index_fraction(&v["needle"])?;
                let course=index_fraction(&v["course"])?;
                let winding=v["u_winding"].as_i64().and_then(|x|i32::try_from(x).ok()).ok_or("invalid chart winding")?;
                if needle.index>=rest.needles.get() {return Err("noncanonical needle index".into());}
                let whole=i64::from(winding)*i64::from(rest.needles.get())+i64::from(needle.index);
                corners.push(chart.from_indices(whole,needle.fraction,course).map_err(|e|format!("invalid authored corner: {e:?}"))?);
            }
            let reference=TriangleReference{patch:PatchKind::SingleLegRegion,corners:corners.try_into().map_err(|_|"missing authored corners")?};
            // A local chart triangle can be individually valid while repeating
            // a shared vertex or seam edge with a contradictory material point.
            // Project all three corners to check exact representability; compare
            // canonical addresses independent of U lift across authored faces.
            for (&id,corner) in source_vertices.iter().zip(&reference.corners) {
                chart.project(corner).map_err(|e|format!("invalid authored corner {id}: {e:?}"))?;
                if let Some(previous)=vertex_addresses.get(&id) {
                    if previous!=&corner.address {return Err(format!("conflicting canonical stitch address for source vertex {id}"));}
                } else {vertex_addresses.insert(id,corner.address.clone());}
            }
            chart.lookup(&reference,[1.0,0.0,0.0],UParity::Native).map_err(|e|format!("invalid authored triangle {ti}: {e:?}"))?;
            let orientation=chart_orientation(&reference,rest);
            // For the same undirected source edge, canonical endpoint identity
            // is necessary but insufficient: winding delta controls interior
            // phase. Compare it in increasing source-vertex order. A uniform
            // whole-turn shift of an entire face leaves each delta unchanged.
            for (i,j) in [(0,1),(1,2),(2,0)] {
                let (a,b)=(source_vertices[i],source_vertices[j]);
                let (wa,wb)=(i64::from(reference.corners[i].u_winding),i64::from(reference.corners[j].u_winding));
                let (edge,delta,third_side)=if a<b{((a,b),wb-wa,orientation)}else{((b,a),wa-wb,-orientation)};
                if let Some(previous)=edge_windings.get_mut(&edge) {
                    if previous.winding_delta!=delta {return Err(format!("conflicting shared-edge winding for source edge {edge:?}"));}
                    // Relative to the same increasing source-edge order, the
                    // two adjacent chart interiors must lie on opposite sides.
                    if previous.uses!=1 || previous.third_side==third_side {
                        return Err(format!("folded or nonmanifold adjacent chart orientation for source edge {edge:?}"));
                    }
                    previous.uses+=1;
                } else {edge_windings.insert(edge,EdgeWitness{winding_delta:delta,third_side,uses:1});}
            }
            faces.insert(ti,AuthoredFace{source_vertices,reference});
        }
        // Preserve exact checked UTF-8 input (even whitespace and decimal
        // spellings). The archive obeys precisely the same byte cap on replay.
        Ok(Self{input:text.as_bytes().to_vec(),product,body_asset,rest_pattern,body_topology_sha256,chart,faces})
    }
    pub(crate) fn validate_binding(&self,piece:&Piece,template:&ProductDocument,side:LegSide)->Result<(),String>{
        if self.chart.identity().piece_id!=piece.id || self.chart.identity().side!=side || self.product!=piece.product
            || self.body_asset!=template.body.key || self.rest_pattern!=template.rest_pattern.key {
            return Err("chart map piece/product/body/rest/side identity mismatch".into());
        }
        Ok(())
    }
    pub(crate) fn input_bytes(&self)->Vec<u8>{ self.input.clone() }

    pub(crate) fn checked_chart(&self)->&StitchChart { &self.chart }
    pub(crate) fn authored_reference(&self, id:u32)->Option<&TriangleReference> {
        self.faces.get(&id).map(|face| &face.reference)
    }
    pub(crate) fn authored_face_count(&self)->usize { self.faces.len() }
    /// A local damage patch must have exactly one explicitly authored face.
    /// Do not synthesize a region-wide or seam-spanning map from sparse data.
    pub(crate) fn local_damage_face(&self)->Result<(u32,[u32;3],&TriangleReference),String>{
        if self.faces.len()!=1 { return Err("local damage requires exactly one authored source face".into()); }
        let (id,face)=self.faces.first_key_value().ok_or("missing authored damage face")?;
        Ok((*id,face.source_vertices,&face.reference))
    }
    pub(crate) fn check_replay_topology(&self,vertices:usize,indices:&[u32])->Result<String,String>{
        if indices.is_empty() || !indices.len().is_multiple_of(3) || indices.iter().any(|&i|i as usize>=vertices) {
            return Err("invalid saved body topology".into());
        }
        let digest=topology_index_sha256(vertices,indices);
        if digest!=self.body_topology_sha256 { return Err("saved body topology SHA256 mismatch".into()); }
        for (&ti,face) in &self.faces {
            if indices.as_chunks::<3>().0.get(ti as usize)!=Some(&face.source_vertices) {
                return Err(format!("saved authored source triangle {ti} ordered topology mismatch"));
            }
        }
        Ok(digest)
    }
    pub(crate) fn check_replay_face(&self,source:u32,vertices:[u32;3])->Result<(),String>{
        let face=self.faces.get(&source).ok_or("unprovided authored source triangle")?;
        if face.source_vertices!=vertices { return Err("saved source triangle winding mismatch".into()); }
        Ok(())
    }
    pub(crate) fn replay_sample(&self,source:u32,vertices:[u32;3],barycentric:[f64;3])->Result<MappedSample,String>{
        self.check_replay_face(source,vertices)?;
        self.chart.lookup(&self.faces[&source].reference,barycentric,UParity::Native)
            .map_err(|e|format!("saved chart corner lookup: {e:?}"))
    }

    pub(crate) fn validate_source(&self,body:&GeneratedMesh,faces:&[SourceFaceReference])->Result<String,String>{
        let digest=topology_sha256(body);
        if digest!=self.body_topology_sha256 { return Err("chart map source topology SHA256 mismatch".into()); }
        for (&ti,face) in &self.faces {
            if body.indices.as_chunks::<3>().0.get(ti as usize)!=Some(&face.source_vertices) {
                return Err(format!("authored source triangle {ti} ordered topology mismatch"));
            }
        }
        let mut seen=BTreeSet::new();
        for face in faces {
            if let Some(authored)=self.faces.get(&face.source_triangle) {
                if authored.source_vertices!=face.source_vertices {return Err("actual source triangle winding mismatch".into());}
                seen.insert(face.source_triangle);
            }
        }
        if seen.len()!=self.faces.len() {return Err("authored chart face missing from actual clipped source/selected side".into());}
        Ok(digest)
    }

    pub(crate) fn samples(
        &self,
        compiled: &crate::StaticAssets,
        faces: &[SourceFaceReference],
        glb: &[u8],
        wardrobe: &[u8],
        overrides: &[u8],
        map_bytes: &[u8],
    ) -> Result<ChartSamples, String> {
        let digest = self.validate_source(&compiled.assets.body_preview, faces)?;
        let raw = &compiled.assets.lod0;
        let prepared = compiled.lods[0].mesh();
        if faces.len()!=raw.tri_count() || raw.indices.len()!=prepared.indices.len() || !raw.indices.len().is_multiple_of(3) {
            return Err("chart face reference count does not match actual prepared corner stream".into());
        }
        let mut triangles=Vec::new();
        let mut seen=BTreeSet::new();
        for (output_triangle,(source, (raw_ids, output_ids))) in faces.iter().zip(raw.indices.as_chunks::<3>().0.iter().zip(prepared.indices.as_chunks::<3>().0)).enumerate(){
            // Tangent splitting may change vertex indices/tangents, but cannot
            // permute triangle corners or alter geometry or material basis.
            for (&r,&p) in raw_ids.iter().zip(output_ids) {
                let r=raw.vertices.get(r as usize).ok_or("invalid raw chart corner")?;
                let p=prepared.vertices.get(p as usize).ok_or("invalid prepared chart corner")?;
                if r.position!=p.position || r.normal!=p.normal || r.uv!=p.uv || r.s_param!=p.s_param
                    || r.stretch!=p.stretch || r.joints!=p.joints || r.weights!=p.weights {
                    return Err("prepared chart corner order or attributes changed".into());
                }
            }
            let Some(authored)=self.faces.get(&source.source_triangle) else { continue; };
            if source.source_vertices!=authored.source_vertices { return Err("actual source triangle winding mismatch".into()); }
            seen.insert(source.source_triangle);
            let mut corners=Vec::with_capacity(3);
            for (&output_vertex,&barycentric) in output_ids.iter().zip(&source.barycentric) {
                let sample=self.chart.lookup(&authored.reference,barycentric,UParity::Native)
                    .map_err(|e|format!("actual chart corner lookup: {e:?}"))?;
                corners.push(json!({"output_vertex":output_vertex,"barycentric":barycentric,"sample":sample}));
            }
            triangles.push(json!({"output_triangle":output_triangle,"source_triangle":source.source_triangle,"source_vertices":source.source_vertices,"corners":corners}));
        }
        if seen.len()!=self.faces.len() {return Err("authored chart face missing from actual clipped source/selected side".into());}
        let mapped=triangles.len();
        let mut lods=vec![json!({"lod":0,"file":"stocking_lod0.glb","glb_sha256":sha256(glb),"status":"sparse_mapped",
            "total_triangles":raw.tri_count(),"mapped_triangles":mapped,"unprovided_triangles":raw.tri_count()-mapped,"triangles":triangles})];
        for (i, lod) in compiled.lods.iter().enumerate().skip(1) {
            lods.push(json!({"lod":i,"file":lod.filename,"status":"unavailable_lod","reason":"lod_collapse_reference_not_implemented","total_triangles":lod.mesh().tri_count(),"mapped_triangles":0}));
        }
        ChartSamples::from_value(json!({"version":1,"piece_id":self.chart.identity().piece_id,"product":self.product,"body_asset":self.body_asset,
            "rest_pattern":self.rest_pattern,"side":self.chart.identity().side,"body_topology_sha256":digest,"chart":self.chart,
            "wardrobe_sha256":sha256(wardrobe),"leg_overrides_sha256":sha256(overrides),"chart_map_sha256":sha256(map_bytes),"lods":lods}))
    }
}
fn hex(bytes:&[u8])->String{bytes.iter().map(|v|format!("{v:02x}")).collect()}
fn sha256(bytes:&[u8])->String{hex(&Sha256::digest(bytes))}
fn topology_sha256(body:&GeneratedMesh)->String{
    topology_index_sha256(body.vertices.len(),&body.indices)
}
fn topology_index_sha256(vertices:usize,indices:&[u32])->String{
    let mut sha=Sha256::new();
    sha.update(DOMAIN);
    sha.update((vertices as u64).to_le_bytes());
    sha.update(((indices.len()/3) as u64).to_le_bytes());
    for &i in indices {sha.update(i.to_le_bytes());}
    hex(&sha.finalize())
}
