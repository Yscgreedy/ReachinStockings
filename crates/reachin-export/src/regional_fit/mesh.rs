//! Strict readback of the generated LOD0 single-leg POSITION/index stream.
//! Not a general glTF reader or a transform/pose renderer.
use reachin_core::leg_override::LegSide;
use reachin_body::skeleton::{bones,Skeleton};
use serde_json::{Value,json};

pub(super) struct Mesh {
    pub positions: Vec<[f32;3]>,
    pub triangles: Vec<[u32;3]>,
    pub identity: Value,
}

pub(super) fn usize_field(v:&Value)->Result<usize,String> {
    v.as_u64().and_then(|v| usize::try_from(v).ok()).ok_or("expected integer index/count".into())
}
fn optional_offset(v:Option<&Value>)->Result<usize,String> { v.map(usize_field).transpose().map(|x|x.unwrap_or(0)) }
fn accessor<'a>(doc:&Value,bin:&'a [u8],index:&Value,ty:&str,component:u64,width:usize)->Result<(&'a [u8],usize),String>{
    let a=doc["accessors"].get(usize_field(index)?).ok_or("missing GLB accessor")?;
    if a["componentType"].as_u64()!=Some(component) || a["type"]!=ty || a.get("sparse").is_some()
        || a.get("normalized").is_some() { return Err("unsupported generated GLB accessor".into()); }
    let view=doc["bufferViews"].get(usize_field(&a["bufferView"])?).ok_or("missing GLB buffer view")?;
    if view["buffer"]!=0 || view.get("byteStride").is_some() { return Err("non-contiguous or external GLB accessor".into()); }
    let base=optional_offset(view.get("byteOffset"))?;
    let length=usize_field(&view["byteLength"])?;
    let view_end=base.checked_add(length).ok_or("GLB view overflow")?;
    let offset=optional_offset(a.get("byteOffset"))?;
    let start=base.checked_add(offset).ok_or("GLB accessor offset overflow")?;
    let count=usize_field(&a["count"])?;
    let n=count.checked_mul(width).ok_or("GLB accessor size overflow")?;
    let end=start.checked_add(n).ok_or("GLB accessor end overflow")?;
    if count==0 || start%4!=0 || end>view_end || view_end>usize_field(&doc["buffers"][0]["byteLength"])? || view_end>bin.len() { return Err("invalid GLB accessor bounds".into()); }
    Ok((bin.get(start..end).ok_or("GLB truncated accessor")?,count))
}

// This reader accepts only the emitter's two-chunk GLB layout. The general
// material reader retains its previous compatibility behavior.
fn container(bytes:&[u8])->Result<(Value,&[u8]),String>{
    let u32_at=|i:usize|bytes.get(i..i.checked_add(4)?).map(|b|u32::from_le_bytes(b.try_into().unwrap()));
    if bytes.get(..4)!=Some(b"glTF")||u32_at(4)!=Some(2)||u32_at(8).map(|x|x as usize)!=Some(bytes.len()){
        return Err("invalid generated GLB header".into());
    }
    let jl=u32_at(12).ok_or("missing GLB JSON chunk")? as usize;
    if u32_at(16)!=Some(0x4e4f_534a)||!jl.is_multiple_of(4){return Err("invalid GLB JSON chunk".into());}
    let end=20usize.checked_add(jl).ok_or("GLB JSON bounds")?;
    let doc=crate::chart_reference::unique_json(bytes.get(20..end).ok_or("truncated GLB JSON")?)
        .map_err(|e|format!("GLB JSON: {e}"))?;
    let bl=u32_at(end).ok_or("missing GLB BIN chunk")? as usize;
    let kind=end.checked_add(4).ok_or("GLB BIN bounds")?;
    let start=end.checked_add(8).ok_or("GLB BIN bounds")?;
    if u32_at(kind)!=Some(0x004e_4942)||!bl.is_multiple_of(4)||start.checked_add(bl)!=Some(bytes.len()){
        return Err("invalid or additional GLB chunks".into());
    }
    Ok((doc,bytes.get(start..).ok_or("truncated GLB BIN")?))
}

fn keys(v:&Value,required:&[&str],optional:&[&str],label:&str)->Result<(),String>{
    let m=v.as_object().ok_or_else(||format!("invalid generated {label} record"))?;
    if required.iter().any(|k|!m.contains_key(*k))||m.keys().any(|k|!required.contains(&k.as_str())&&!optional.contains(&k.as_str())){
        return Err(format!("unsupported generated {label} fields"));
    }
    Ok(())
}

// The package resolves the exact bundled source and the emitter clones its
// calibrated bind skeleton. JOINTS_0 indexes skin.joints, not node IDs;
// require the generated identity/order and verify actual bind data and nodes.
fn validate_skin(doc:&Value,bin:&[u8],expected:&Skeleton)->Result<(),String>{
    if expected.joint_count()!=14{return Err("unexpected bundled bind skeleton".into());}
    let skin=&doc["skins"][0];
    keys(skin,&["name","inverseBindMatrices","skeleton","joints"],&[],"skin")?;
    if skin["joints"]!=json!((0..14).collect::<Vec<_>>())||skin["skeleton"]!=0||skin["name"]!="UE5_MetaHuman_LowerBody"{
        return Err("noncanonical generated skin joint order or root".into());
    }
    let nodes=doc["nodes"].as_array().ok_or("missing generated GLB nodes")?;
    if nodes.len()!=15{return Err("noncanonical generated node count".into());}
    let mut children=vec![Vec::new();14];
    for (i,j) in expected.joints.iter().enumerate(){if let Some(parent)=j.parent{children[parent].push(i);}}
    for (i,j) in expected.joints.iter().enumerate(){
        let node=&nodes[i];keys(node,&["name","translation"],&["children"],"joint node")?;
        let translations=node["translation"].as_array().ok_or("invalid generated joint translation")?;
        let wrong_children=if children[i].is_empty(){node.get("children").is_some()}else{node["children"]!=json!(children[i])};
        if node["name"]!=j.name||translations.len()!=3||translations.iter().zip(j.local_translation.to_array()).any(|(v,x)|{
            !v.as_f64().is_some_and(|f|f.is_finite()&&(f as f32)==x)
        })||wrong_children{
            return Err(format!("noncanonical generated joint name, hierarchy or bind translation at {i}"));
        }
    }
    let (ibm,count)=accessor(doc,bin,&skin["inverseBindMatrices"],"MAT4",5126,64)?;
    if count!=14{return Err("noncanonical generated inverse bind count".into());}
    for (j,data) in expected.joints.iter().zip(ibm.as_chunks::<64>().0){
        for (chunk,x) in data.as_chunks::<4>().0.iter().zip(j.inverse_bind_matrix.to_cols_array()){
            let value=f32::from_le_bytes(*chunk);
            if !value.is_finite()||value!=x{return Err("noncanonical generated inverse bind matrix".into());}
        }
    }
    Ok(())
}

pub(super) fn read(bytes:&[u8],side:LegSide,expected:&Skeleton)->Result<Mesh,String>{
    read_lod(bytes,side,expected,0)
}

pub(super) fn read_lod(bytes:&[u8],side:LegSide,expected:&Skeleton,lod:usize)->Result<Mesh,String>{
    if lod>2{return Err("unsupported selected-leg LOD".into());}
    let (doc,bin)=container(bytes)?;
    // Exact generated geometry-bearing records, not arbitrary glTF. No
    // compressed accessors, instancing, morphs, alternate scenes or animations.
    keys(&doc,&["asset","extensionsUsed","scene","scenes","nodes","skins","meshes","materials","textures","images","bufferViews","accessors","buffers"],&["samplers"],"GLB root")?;
    keys(&doc["asset"],&["version","generator"],&[],"asset")?;
    if doc["asset"]["version"]!="2.0"||doc["asset"]["generator"]!="ReachinStockings 0.1.0" || doc["meshes"].as_array().map(Vec::len)!=Some(1)
        || doc["skins"].as_array().map(Vec::len)!=Some(1) || doc["buffers"].as_array().map(Vec::len)!=Some(1)
        || doc["materials"].as_array().map(Vec::len)!=Some(1){
        return Err("not the generated single-leg LOD0 GLB".into());
    }
    let extensions=doc["extensionsUsed"].as_array().ok_or("missing generated extension list")?;
    let allowed=["KHR_materials_sheen","KHR_materials_clearcoat","KHR_materials_anisotropy","KHR_materials_specular"];
    if extensions.iter().any(|v|!v.as_str().is_some_and(|s|allowed.contains(&s)))
        || !allowed[..3].iter().all(|s|extensions.iter().filter(|v|v.as_str()==Some(*s)).count()==1)
        || extensions.iter().filter(|v|v.as_str()==Some(allowed[3])).count()>1 {
        return Err("unsupported generated GLB geometry extension".into());
    }
    keys(&doc["buffers"][0],&["byteLength"],&[],"buffer")?;
    let logical=usize_field(&doc["buffers"][0]["byteLength"])?;
    if !bin.get(logical..).is_some_and(|pad|pad.len()<=3&&pad.iter().all(|&b|b==0)){return Err("invalid generated buffer size/padding".into());}
    for v in doc["bufferViews"].as_array().ok_or("missing generated buffer views")?{
        keys(v,&["buffer","byteOffset","byteLength"],&["target"],"buffer view")?;
    }
    for a in doc["accessors"].as_array().ok_or("missing generated accessors")?{
        keys(a,&["bufferView","componentType","count","type"],&["min","max"],"accessor")?;
    }
    if doc["scenes"].as_array().map(Vec::len)!=Some(1)||doc["scene"]!=0{return Err("noncanonical generated scene".into());}
    let scene=&doc["scenes"][0];keys(scene,&["name","nodes"],&[],"scene")?;
    if scene["name"]!="ReachinStockingsScene"||scene["nodes"]!=json!([0,14]){return Err("noncanonical generated scene roots".into());}
    validate_skin(&doc,bin,expected)?;
    let mesh=&doc["meshes"][0];keys(mesh,&["name","primitives","extras"],&[],"mesh")?;
    if mesh["name"]!=format!("Stocking_LOD{lod}")||mesh["primitives"].as_array().map(Vec::len)!=Some(1){return Err("unsupported generated mesh or morph".into());}
    let node=&doc["nodes"][14];keys(node,&["name","mesh","skin"],&[],"garment node")?;
    if node["name"]!=mesh["name"]||node["mesh"]!=0||node["skin"]!=0{return Err("garment node is not the canonical untransformed bind mesh".into());}
    keys(&mesh["extras"],&["reachin_single_leg_v1"],&[],"mesh identity")?;
    let identity=mesh["extras"]["reachin_single_leg_v1"].clone();
    if !identity.is_object()||identity["lod"]!=json!(lod){return Err(format!("missing LOD{lod} single-leg identity"));}
    let primitive=&mesh["primitives"][0];keys(primitive,&["attributes","indices","material"],&[],"primitive")?;
    keys(&primitive["attributes"],&["POSITION","NORMAL","TEXCOORD_0","JOINTS_0","WEIGHTS_0"],&["TANGENT"],"primitive attributes")?;
    if primitive["material"]!=0{return Err("noncanonical generated primitive material".into());}
    let (p,n)=accessor(&doc,bin,&primitive["attributes"]["POSITION"],"VEC3",5126,12)?;
    let (i,ni)=accessor(&doc,bin,&primitive["indices"],"SCALAR",5125,4)?;
    let (j,nj)=accessor(&doc,bin,&primitive["attributes"]["JOINTS_0"],"VEC4",5123,8)?;
    let (w,nw)=accessor(&doc,bin,&primitive["attributes"]["WEIGHTS_0"],"VEC4",5126,16)?;
    if n!=nj||n!=nw{return Err("GLB selected-leg skin stream count mismatch".into());}
    if n>1_000_000||ni>6_000_000||!ni.is_multiple_of(3){return Err("unsupported GLB mesh bounds".into());}
    for (j,w) in j.as_chunks::<8>().0.iter().zip(w.as_chunks::<16>().0){
        let mut total=0_f64;let mut own=false;
        for k in 0..4{
            let joint=usize::from(u16::from_le_bytes(j[k*2..k*2+2].try_into().unwrap()));
            let weight=f64::from(f32::from_le_bytes(w[k*4..k*4+4].try_into().unwrap()));
            if !weight.is_finite()||weight<0.||joint>bones::BALL_R{return Err("invalid actual GLB skin ownership".into());}
            if weight>0.{
                let this_side=match side{LegSide::Left=>(bones::THIGH_L..=bones::BALL_L).contains(&joint),
                    LegSide::Right=>(bones::THIGH_R..=bones::BALL_R).contains(&joint)};
                if joint>1&&!this_side{return Err("foreign actual GLB leg ownership".into());}
                own|=this_side;total+=weight;
            }
        }
        if !own||(total-1.).abs()>1e-4{return Err("unresolved actual GLB leg ownership".into());}
    }
    let positions:Vec<[f32;3]>=p.as_chunks::<12>().0.iter().map(|p|std::array::from_fn(|i|f32::from_le_bytes(p[i*4..i*4+4].try_into().unwrap()))).collect();
    if positions.iter().flatten().any(|v|!v.is_finite()) { return Err("non-finite GLB position".into()); }
    let triangles:Vec<[u32;3]>=i.as_chunks::<12>().0.iter().map(|t|std::array::from_fn(|i|u32::from_le_bytes(t[i*4..i*4+4].try_into().unwrap()))).collect();
    if triangles.iter().any(|t|t.iter().any(|&i|i as usize>=positions.len())) { return Err("GLB triangle index out of bounds".into()); }
    Ok(Mesh{positions,triangles,identity})
}

/// Generated full reference preview OBJ is a triangle list in original body
/// ordinal order. Positions are never used as garment path observations.
pub(super) fn body_topology(bytes:&[u8])->Result<(usize,Vec<u32>),String>{
    let text=std::str::from_utf8(bytes).map_err(|_|"invalid generated preview OBJ UTF-8")?;
    let mut count=0usize;
    let mut indices=Vec::new();
    for line in text.lines(){
        let mut parts=line.split_whitespace();
        match parts.next(){
            Some("v")=>{
                if parts.count()!=3 {return Err("invalid generated preview vertex".into());}
                count+=1;
            },
            Some("f")=>{
                let a=parts.map(|x|x.split('/').next().unwrap_or("").parse::<u32>().ok().and_then(|i|i.checked_sub(1)).ok_or("invalid generated preview face".to_string())).collect::<Result<Vec<_>,_>>()?;
                if a.len()!=3 || a.iter().any(|&i|i as usize>=count){return Err("invalid generated preview triangle".into());}
                indices.extend(a);
            },
            _=>{},
        }
        if count>1_000_000 || indices.len()>6_000_000 {return Err("generated preview topology exceeds limits".into());}
    }
    if count==0||indices.is_empty(){return Err("empty generated preview topology".into());}
    Ok((count,indices))
}
