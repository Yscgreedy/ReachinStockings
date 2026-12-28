"""Actual exact-bound LOD0 chart damage -> stock Blender glTF/Cycles A/B.

One public authored neutral source face; no mesh tear, managed shader or
measured textile/contact claim. The stock graph consumes base/alpha, normal
and ORM; OpticsV1 and body-occlusion remain separately checked data.
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
import zlib

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_blender53_managed_visual as view
from test_blender_single_leg import jwrite, wardrobe_inputs

ROOT = HERE.parent
TOPOLOGY = "7d13cc5a1549a9c2c48c2515da9b50bf1f425ca513610c13816e2fece4ffe6d4"
FACE, VERTICES = 5033, [2649, 2632, 2625]


def sha(data):
    return hashlib.sha256(data).hexdigest()


def invoke(cli, *args, success=True):
    r = subprocess.run([str(cli), *map(str,args)], capture_output=True, text=True, timeout=240)
    assert (r.returncode == 0) == success, (r.args, r.stdout, r.stderr)
    return r


def glb(path):
    data=path.read_bytes()
    assert data[:4]==b"glTF" and struct.unpack_from("<I",data,8)[0]==len(data)
    length=struct.unpack_from("<I",data,12)[0]
    doc=json.loads(data[20:20+length])
    assert data[24+length:28+length]==b"BIN\0"
    return doc,data[28+length:]


def stream(doc,bin,index):
    accessor=doc["accessors"][index]
    b=doc["bufferViews"][accessor["bufferView"]]
    start=b.get("byteOffset",0)+accessor.get("byteOffset",0)
    widths={5126:4,5125:4,5123:2,5121:1}
    counts={"SCALAR":1,"VEC2":2,"VEC3":3,"VEC4":4,"MAT4":16}
    n=widths[accessor["componentType"]]*counts[accessor["type"]]*accessor["count"]
    return bin[start:start+n]


def glb_streams_and_images(path):
    doc,bin=glb(path)
    prim,=doc["meshes"][0]["primitives"]
    streams={name:stream(doc,bin,i) for name,i in prim["attributes"].items()}
    streams["indices"]=stream(doc,bin,prim["indices"])
    streams["inverseBindMatrices"]=stream(doc,bin,doc["skins"][0]["inverseBindMatrices"])
    mat=doc["materials"][prim["material"]]
    def image(texture):
        img=doc["images"][doc["textures"][texture]["source"]]
        b=doc["bufferViews"][img["bufferView"]]
        offset=b.get("byteOffset",0)
        return bin[offset:offset+b["byteLength"]]
    material={
        "base": image(mat["pbrMetallicRoughness"]["baseColorTexture"]["index"]),
        "orm": image(mat["pbrMetallicRoughness"]["metallicRoughnessTexture"]["index"]),
        "normal":image(mat["normalTexture"]["index"]),
    }
    optic,=[x for x in doc["images"] if x.get("name")=="OpticsV1"]
    b=doc["bufferViews"][optic["bufferView"]];offset=b.get("byteOffset",0)
    material["optics"]=bin[offset:offset+b["byteLength"]]
    return streams, material


def decode_png(data):
    # Independent 8-bit truecolor PNG decoder for exact raw channels.
    assert data[:8]==b"\x89PNG\r\n\x1a\n"
    at=8;compressed=b""
    while at<len(data):
        n=struct.unpack_from(">I",data,at)[0]
        kind=data[at+4:at+8];body=data[at+8:at+8+n];at+=12+n
        if kind==b"IHDR":
            w,h,depth,color,comp,filt,interlace=struct.unpack(">IIBBBBB",body)
            assert depth==8 and color in (2,6) and comp==filt==interlace==0
            c={2:3,6:4}[color]
        elif kind==b"IDAT":compressed+=body
        elif kind==b"IEND":break
    raw=zlib.decompress(compressed);stride=w*c
    assert len(raw)==h*(1+stride)
    prev=bytearray(stride);result=bytearray()
    def paeth(a,b,c):
        p=a+b-c;da,db,dc=abs(p-a),abs(p-b),abs(p-c)
        return a if da<=db and da<=dc else b if db<=dc else c
    for y in range(h):
        typ=raw[y*(stride+1)]
        cur=bytearray(raw[y*(stride+1)+1:(y+1)*(stride+1)])
        assert typ<=4
        for i in range(stride):
            a=cur[i-c] if i>=c else 0;b=prev[i];d=prev[i-c] if i>=c else 0
            predictor=(0,a,b,(a+b)//2,paeth(a,b,d))[typ]
            cur[i]=(cur[i]+predictor)&255
        result.extend(cur);prev=cur
    return w,h,c,bytes(result)


def fixture(cli, baseline_cli, work):
    source=work/"source";source.mkdir()
    recipe=json.loads((ROOT/"validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee",s_start=0.,s_end=.62,open_toe=True)
    recipe["pose"].update(mannequin="cc0_female_standard",preset="relaxed",knee_bend=0.,
                          hip_shift=0.,heel_arch=0.,animate_walk=False)
    recipe["industrial"]["tension"]["contact"]=False
    recipe["textile"].update(pattern="none",damage_runs=0.)
    recipe["export"].update(macro_resolution=1024,micro_resolution=64,export_lods=True,optics_v1=True,
                            fit_basis="target_neutral",export_body_squish_morph=False)
    rp=source/"recipe.json";jwrite(rp,recipe)
    ns="fixtures/explicit-local-damage";piece=ns+"/piece"
    product=json.loads(invoke(cli,"migrate-product","--recipe",rp,"--namespace",ns).stdout)
    wardrobe,overrides=wardrobe_inputs(product,piece,"left")
    wd=source/"wardrobe.json";ov=source/"leg_overrides.json";cm=source/"chart_map.json"
    jwrite(wd,wardrobe);jwrite(ov,overrides)
    chart={"chart_id":"explicit-local-illustrative-patch","mapping_version":1,"region":"calf","course_end":"closed",
           "start_mm":100.,"length_mm":200.,"circumference_mm":220.,"needle_count":100,"course_count":100}
    def corner(n,c):
        return {"needle":{"index":n,"fraction":0.},"course":{"index":c,"fraction":0.},"u_winding":0}
    m={"version":1,"piece_id":piece,"product":product["product"]["key"],"body_asset":product["body"]["key"],
       "rest_pattern":product["rest_pattern"]["key"],"side":"left","body_topology_sha256":TOPOLOGY,
       "chart":chart,"faces":[{"source_triangle":FACE,"source_vertices":VERTICES,
                              "corners":[corner(20,20),corner(80,20),corner(20,80)]}]}
    jwrite(cm,m)
    argv=("--wardrobe",wd,"--overrides",ov,"--chart-map",cm)
    base=work/"baseline";invoke(cli,"single-leg",*argv,"--out",base)
    if baseline_cli:
        old=work/"legacy-executable"
        invoke(baseline_cli,"single-leg",*argv,"--out",old)
        assert {p.name:sha(p.read_bytes()) for p in base.iterdir()}=={p.name:sha(p.read_bytes()) for p in old.iterdir()}
    layer={"version":1,"chart":{"piece_id":piece,"side":"left","chart_id":chart["chart_id"],
            "region":"calf","mapping_version":1},"rest_pattern":m["rest_pattern"],
        "rest":{"dimensions":{k:chart[k] for k in ("region","start_mm","length_mm","circumference_mm")},
                "needles":100,"courses":100},"course_end":"closed","marks":[]}
    binding={"version":1,"wardrobe_sha256":sha((base/"wardrobe.json").read_bytes()),
             "leg_overrides_sha256":sha((base/"leg_overrides.json").read_bytes()),
             "chart_map_sha256":sha((base/"chart_map.json").read_bytes()),
             "baseline_lod0_glb_sha256":sha((base/"stocking_lod0.glb").read_bytes()),"layer":layer}
    receipts={}
    for label in ("empty","hole","thinning"):
        layer["marks"]=[] if label=="empty" else [{"kind":label,"center":[40.,40.],"angle_deg":0.,
                "length":8.,"width":8.,"severity":1.,"seed":17}]
        path=source/(label+".json");jwrite(path,binding)
        target=work/label
        invoke(cli,"single-leg-damage",*argv,"--damage-binding",path,"--out",target)
        receipts[label]=json.loads((target/"damage_manifest.json").read_text())
        print("LOCAL_DAMAGE_PACKAGE",label,receipts[label]["changes"],flush=True)
    assert (work/"empty"/"stocking_lod0.glb").read_bytes()==(base/"stocking_lod0.glb").read_bytes()
    assert receipts["empty"]["active_marks"]==0
    assert receipts["hole"]["active_marks"]==receipts["thinning"]["active_marks"]==1
    hole_binding=json.loads((source/"hole.json").read_text())
    tiny={"kind":"hole","center":[44.5,44.5],"angle_deg":0.,"length":0.125,
          "width":0.125,"severity":1.,"seed":91}
    # This exact tiny mark was independently shown to have no samples but to
    # disappear silently when pooled with the valid hole in an earlier build.
    # Zero-strength controls are deliberately allowed and cannot change GLB.
    zero=copy.deepcopy(tiny);zero["severity"]=0.
    for label,marks,effect in [
        ("zero_only",[zero,zero],"empty"),
        ("hole_zero_controls",[zero,*hole_binding["layer"]["marks"],zero],"hole")]:
        control=copy.deepcopy(hole_binding);control["layer"]["marks"]=marks
        path=source/(label+".json");jwrite(path,control)
        target=work/label
        invoke(cli,"single-leg-damage",*argv,"--damage-binding",path,"--out",target)
        receipt=json.loads((target/"damage_manifest.json").read_text())
        assert receipt["active_marks"]==receipts[effect]["active_marks"]
        assert receipt["changes"]==receipts[effect]["changes"]
        for filename in ("stocking_lod0.glb","OpticsV1.png","BodyOcclusionMask.png"):
            assert (target/filename).read_bytes()==(work/effect/filename).read_bytes()
        print("LOCAL_DAMAGE_ZERO_CONTROL",label,flush=True)
    original=hole_binding["layer"]["marks"][0]
    for label,marks,reason in [
        ("tiny_only",[tiny],"no supported macro texel samples"),
        ("visible_plus_unsampled",[original,tiny],"at most one active mark"),
        ("unsampled_plus_visible",[tiny,original],"at most one active mark"),
        ("two_visible_marks",[original,original],"at most one active mark")]:
        rejected=copy.deepcopy(hole_binding);rejected["layer"]["marks"]=marks
        path=source/(label+".json");jwrite(path,rejected)
        dest=work/("rejected-"+label)
        r=invoke(cli,"single-leg-damage",*argv,"--damage-binding",path,"--out",dest,success=False)
        assert reason in r.stderr and not dest.exists(),r.stderr
        print("LOCAL_DAMAGE_REJECT",label,flush=True)
    # Rejection must not create/overwrite a destination; positive output
    # remained readable after all negatives.
    wrong=copy.deepcopy(binding);wrong["baseline_lod0_glb_sha256"]="0"*64
    wrong_hash=source/"stale_baseline.json";jwrite(wrong_hash,wrong)
    wrong=copy.deepcopy(binding);wrong["chart_map_sha256"]="0"*64
    wrong_chart=source/"stale_chart.json";jwrite(wrong_chart,wrong)
    wrong=copy.deepcopy(binding);wrong["layer"]["chart"]["side"]="right"
    wrong_side=source/"wrong_side.json";jwrite(wrong_side,wrong)
    wrong=copy.deepcopy(binding);wrong["layer"]["rest_pattern"]["revision"]+=1
    wrong_rest=source/"wrong_rest.json";jwrite(wrong_rest,wrong)
    wrong=copy.deepcopy(binding);wrong["layer"]["marks"][0]["kind"]="run"
    wrong_kind=source/"wrong_kind.json";jwrite(wrong_kind,wrong)
    wrong=copy.deepcopy(binding);wrong["layer"]["marks"][0]["center"]=[22.,22.]
    wrong_support=source/"wrong_support.json";jwrite(wrong_support,wrong)
    wrong=copy.deepcopy(binding);wrong["layer"]["marks"][0]["width"]=60.
    wrong_wide=source/"wide_support.json";jwrite(wrong_wide,wrong)
    for i,(path,reason) in enumerate([
        (wrong_hash,"baseline LOD0 GLB SHA mismatch"),(wrong_chart,"document/chart SHA mismatch"),
        (wrong_side,"damage chart"),(wrong_rest,"damage chart"),(wrong_kind,"hole and thinning"),
        (wrong_support,"single authored chart triangle"),(wrong_wide,"chart seam or terminal course")]):
        dest=work/f"rejected-{i}"
        r=invoke(cli,"single-leg-damage",*argv,"--damage-binding",path,"--out",dest,success=False)
        assert reason in r.stderr,r.stderr
        assert not dest.exists()
        print("LOCAL_DAMAGE_REJECT",path.stem,flush=True)
    existing=work/"existing";existing.mkdir()
    (existing/"sentinel").write_bytes(b"keep")
    invoke(cli,"single-leg-damage",*argv,"--damage-binding",source/"hole.json","--out",existing,success=False)
    assert list(existing.iterdir())==[existing/"sentinel"] and (existing/"sentinel").read_bytes()==b"keep"
    print("LOCAL_DAMAGE_REJECT existing_directory",flush=True)
    # A second individually meaningful source face is still unsupported:
    # sparse disconnected chart faces are not a full damage atlas.
    multi=copy.deepcopy(m)
    multi["faces"].append({"source_triangle":4992,"source_vertices":[2613,2617,2624],
                           "corners":[corner(20,20),corner(80,20),corner(20,80)]})
    mp=source/"multi_chart.json";jwrite(mp,multi)
    mb=copy.deepcopy(binding);mb["chart_map_sha256"]=sha(mp.read_bytes())
    mbp=source/"multi_binding.json";jwrite(mbp,mb)
    dest=work/"rejected-multi"
    r=invoke(cli,"single-leg-damage","--wardrobe",wd,"--overrides",ov,"--chart-map",mp,
             "--damage-binding",mbp,"--out",dest,success=False)
    assert "exactly one authored source face" in r.stderr and not dest.exists()
    print("LOCAL_DAMAGE_REJECT multi_chart",flush=True)
    dup=source/"duplicate_binding.json"
    dup.write_text('{"version": 1, '+(source/"hole.json").read_text()[1:])
    dest=work/"rejected-duplicate"
    r=invoke(cli,"single-leg-damage",*argv,"--damage-binding",dup,"--out",dest,success=False)
    assert "duplicate" in r.stderr and not dest.exists()
    print("LOCAL_DAMAGE_REJECT duplicate_binding_key",flush=True)
    return receipts


def independent_support_texels(receipt,label,size):
    # Independent nominal mark oracle: the authored triangle is explicit
    # (not inferred from render UV), then solve its affine chart coordinates
    # from pixel centers. Match the published hole/thinning support formula.
    tri=receipt["actual_uv_corners"]; chart=receipt["authored_needle_course_corners"]
    assert chart==[[20.,20.],[80.,20.],[20.,80.]]
    assert receipt["source_triangle"]==FACE and receipt["source_vertices"]==VERTICES
    a,b,c=tri
    dx=(b[0]-a[0],b[1]-a[1]);dy=(c[0]-a[0],c[1]-a[1])
    det=dx[0]*dy[1]-dx[1]*dy[0]
    phase=((17*0x9e3779b9)&0xffffffff)/4294967296.*math.tau
    active=set()
    for row in range(max(0,math.floor((1.-max(p[1] for p in tri))*size)),min(size,math.ceil((1.-min(p[1] for p in tri))*size))):
        v=1.-(row+.5)/size
        for col in range(max(0,math.floor(min(p[0] for p in tri)*size)),min(size,math.ceil(max(p[0] for p in tri)*size))):
            u=(col+.5)/size
            q=(u-a[0],v-a[1])
            s=(q[0]*dy[1]-q[1]*dy[0])/det
            t=(dx[0]*q[1]-dx[1]*q[0])/det
            weights=(1.-s-t,s,t)
            if min(weights)<=0.:continue
            x,y=[sum(weights[i]*chart[i][axis] for i in range(3)) for axis in range(2)]
            du=(x-40.+50.)%100.-50.;along=y-40.
            along_norm=2.*along/8.
            across=2.*du/8.
            r=math.hypot(across+.08*math.sin(along*2.+phase),along_norm)
            if abs(along_norm)>=1.4 or r>=1.4:continue
            core=max(0.,min(1.,(1.-r)*3.))
            rim=max(0.,1.-abs(r-1.)*2.5)
            if (label=="hole" and (core>0. or rim>0.)) or (label=="thinning" and core>0.):
                active.add(row*size+col)
    return active


def check_bytes(work, receipts):
    before,base_images=glb_streams_and_images(work/"baseline"/"stocking_lod0.glb")
    _,_,_,empty_occ=decode_png((work/"empty"/"BodyOcclusionMask.png").read_bytes())
    _,_,_,empty_optics=decode_png((work/"empty"/"OpticsV1.png").read_bytes())
    before_decodes={k:decode_png(v) for k,v in base_images.items()}
    for label in ("hole","thinning"):
        r=receipts[label];p=work/label
        streams,maps=glb_streams_and_images(p/"stocking_lod0.glb")
        assert before==streams
        assert sha(maps["base"])==r["base_color_png_sha256"]
        assert maps["optics"]==(p/"OpticsV1.png").read_bytes()
        assert sha(maps["optics"])==r["optics_v1_png_sha256"]
        assert sha((p/"BodyOcclusionMask.png").read_bytes())==r["body_occlusion_proxy_png_sha256"]
        w,h,c,a=before_decodes["base"]
        aa=decode_png(maps["base"])[3]
        oo=decode_png((p/"OpticsV1.png").read_bytes())[3]
        oc=decode_png((p/"BodyOcclusionMask.png").read_bytes())[3]
        assert (w,h,c)==(1024,1024,4)
        lo,hi=(r["padded_support_uv"][k] for k in ("lo","hi"))
        alpha_changes=[i for i in range(w*h) if a[4*i+3]!=aa[4*i+3]]
        assert all(a[i:i+3]==aa[i:i+3] for i in range(0,len(a),4))
        assert len(alpha_changes)==r["changes"]["alpha"]>0
        expected=independent_support_texels(r,label,w)
        assert set(alpha_changes)==expected,(label,len(alpha_changes),len(expected))
        for i in alpha_changes:
            u=(i%w+.5)/w;v=1.-(i//w+.5)/h
            assert lo[0]<=u<=hi[0] and lo[1]<=v<=hi[1]
            assert oo[3*i:3*i+3]==bytes((0,0,aa[4*i+3]))
            if aa[4*i+3]==0:
                assert oc[4*i]==0
        for kind in ("normal","orm"):
            _,_,c,before_map=before_decodes[kind];new_map=decode_png(maps[kind])[3]
            changed=sum(before_map[i:i+c]!=new_map[i:i+c] for i in range(0,len(before_map),c))
            assert changed==r["changes"][kind]>0
        changed_optics=sum(empty_optics[i:i+3]!=oo[i:i+3] for i in range(0,len(oo),3))
        changed_occ=sum(empty_occ[i:i+4]!=oc[i:i+4] for i in range(0,len(oc),4))
        assert changed_optics==r["changes"]["optics_v1"] and changed_occ==r["changes"]["body_occlusion_proxy"]
        r["stock_glb_raw_readback"]={"alpha_changed":len(alpha_changes),"zero_alpha_changed":sum(aa[4*i+3]==0 for i in alpha_changes),
            "min_before_alpha":min(a[4*i+3] for i in alpha_changes),"min_after_alpha":min(aa[4*i+3] for i in alpha_changes),
            "stock_geometry_streams_exact":True,"body_occlusion_proxy_changed":changed_occ}
        assert min(aa[4*i+3] for i in alpha_changes)<min(a[4*i+3] for i in alpha_changes)
        assert (r["stock_glb_raw_readback"]["zero_alpha_changed"]>0)==(label=="hole")


def close_view(package,receipt):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert bpy.ops.import_scene.gltf(filepath=str(package/"stocking_lod0.glb"))=={"FINISHED"}
    obj,mat=view.only_stocking()
    obj.name="Local damage LOD0"
    bsdf,=[n for n in mat.node_tree.nodes if n.bl_idname=="ShaderNodeBsdfPrincipled"]
    alpha,=bsdf.inputs["Alpha"].links
    assert alpha.from_node.bl_idname=="ShaderNodeTexImage"
    assert alpha.from_node.image.packed_file
    assert bsdf.inputs["Normal"].is_linked
    assert bsdf.inputs["Roughness"].is_linked
    graph=sorted((l.from_node.bl_idname,l.from_socket.identifier,l.to_node.bl_idname,l.to_socket.identifier) for l in mat.node_tree.links)
    backing=view.read_bundled_body()
    view.WIDTH=view.HEIGHT=192
    view.SAMPLES=32
    scene,cam,lights=view.setup_scene()
    ev=obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    m=ev.to_mesh()
    try:
        m.calc_loop_triangles()
        vs=[tuple(ev.matrix_world@v.co) for v in m.vertices]
        faces=[tuple(t.vertices) for t in m.loop_triangles]
        coords=[tuple(m.uv_layers.active.data[i].uv) for i in range(len(m.loops))]
        tri_uv=[[coords[i] for i in t.loops] for t in m.loop_triangles]
        target_uv=receipt["actual_uv_corners"]
        matches=[i for i,uv in enumerate(tri_uv) if all(any(math.dist(a,b)<1e-6 for b in uv) for a in target_uv)]
        target,=matches
        q=[Vector(vs[i]) for i in faces[target]]
        center=sum(q,Vector())/3
        normal=(q[1]-q[0]).cross(q[2]-q[0]).normalized()
        cam.location=center+normal*.35
        cam.rotation_euler=(center-cam.location).to_track_quat("-Z","Y").to_euler()
        cam.data.ortho_scale=.075
        right=cam.rotation_euler.to_matrix()@Vector((1,0,0));up=cam.rotation_euler.to_matrix()@Vector((0,1,0))
        for index,li in enumerate(lights):
            li.location=center+normal*.24+right*((-.16,.16)[index])+up*.12
            li.rotation_euler=(center-li.location).to_track_quat("-Z","Y").to_euler()
            li.data.energy=(5.,3.)[index];li.data.size=.16;li.data.size_y=.22
        bpy.context.view_layer.update()
        tree=BVHTree.FromPolygons(vs,faces,all_triangles=True)
        box=receipt["padded_support_uv"]
        lo,hi=box["lo"],box["hi"]
        def bary(p,tri):
            a,b,c=map(Vector,tri);u=b-a;v=c-a;w=p-a
            uu,uv,vv=u.dot(u),u.dot(v),v.dot(v)
            den=uu*vv-uv*uv
            w1=(vv*w.dot(u)-uv*w.dot(v))/den
            w2=(uu*w.dot(v)-uv*w.dot(u))/den
            return 1.-w1-w2,w1,w2
        patch=[];control=[]
        dim=view.WIDTH
        for y in range(dim):
            for x in range(dim):
                origin=cam.location+right*((x+.5)/dim-.5)*cam.data.ortho_scale+up*((y+.5)/dim-.5)*cam.data.ortho_scale
                hit,_,i,_=tree.ray_cast(origin,-normal)
                if i is None:continue
                if i==target:
                    weights=bary(hit,[vs[j] for j in faces[i]])
                    uv=[sum(weights[k]*tri_uv[i][k][axis] for k in range(3)) for axis in (0,1)]
                    if all(lo[k]<=uv[k]<=hi[k] for k in (0,1)):
                        patch.append(y*dim+x);continue
                # Only compare distant geometry pixels, not the immediate
                # boundary of the edited texel filter footprint.
                if i!=target:control.append(y*dim+x)
    finally:
        ev.to_mesh_clear()
    assert len(patch)>100 and len(control)>100,(len(patch),len(control))
    scene.render.resolution_x=scene.render.resolution_y=view.WIDTH
    return scene,obj,graph,view.surface(obj)[2],patch,control


def save_display(scene,exr,path):
    # Identical fixed viewing exposure for all raw EXRs. This avoids a
    # clipped Standard display of the intentionally close-lit patch.
    settings=scene.render.image_settings
    original=(settings.file_format,settings.color_mode,settings.color_depth,
              scene.view_settings.view_transform,scene.view_settings.exposure)
    image=bpy.data.images.load(str(exr),check_existing=False)
    try:
        scene.view_settings.view_transform="Standard"
        scene.view_settings.exposure=-2.5
        settings.file_format="PNG";settings.color_mode="RGB";settings.color_depth="8"
        image.save_render(str(path),scene=scene)
    finally:
        bpy.data.images.remove(image)
        settings.file_format,settings.color_mode,settings.color_depth=original[:3]
        scene.view_settings.view_transform,scene.view_settings.exposure=original[3:]
    w,h,c,data=decode_png(path.read_bytes())
    assert (w,h,c)==(view.WIDTH,view.HEIGHT,3)
    assert sum(min(data[i:i+3])>=250 for i in range(0,len(data),3))<w*h//100
    return data


def render_compare(work,receipts):
    target=receipts["hole"]
    scene,obj,graph,geometry,patch,control=close_view(work/"baseline",target)
    a=view.render(scene,work/"baseline.exr")
    a_display=save_display(scene,work/"baseline.exr",work/"baseline-display.png")
    for label in ("hole","thinning"):
        scene,obj,g,geo,mask,ctrl=close_view(work/label,target)
        assert (g,geo,mask,ctrl)==(graph,geometry,patch,control)
        b=view.render(scene,work/(label+".exr"))
        display=save_display(scene,work/(label+".exr"),work/(label+"-display.png"))
        # PNG byte rows run top-down, while Blender render pixels and the
        # ray masks above run bottom-up. Quantified visible output, not
        # only potentially saturated linear radiance.
        def display_diff(i):
            k=((view.HEIGHT-1-i//view.WIDTH)*view.WIDTH+i%view.WIDTH)*3
            return max(abs(a_display[k+j]-display[k+j]) for j in range(3))
        visible_pixels=sum(display_diff(i)>2 for i in patch)
        assert visible_pixels>20,(label,visible_pixels)
        diff=[abs(view.luma(a,i)-view.luma(b,i)) for i in patch]
        distant=[abs(view.luma(a,i)-view.luma(b,i)) for i in control]
        assert sum(x>.005 for x in diff)>20,(label,len(diff),max(diff),sum(x>.005 for x in diff))
        assert math.fsum(distant)/len(distant)<.01*math.fsum(diff)/len(diff)
        assert "FINISHED" in bpy.ops.file.pack_all()
        save=work/(label+".blend")
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(save))
        hidden=work/(label+"-temporarily-hidden")
        (work/label).rename(hidden)
        try:
            assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(save),load_ui=False,use_scripts=False)
            repeat=view.render(bpy.context.scene,work/(label+"-reopen.exr"))
        finally:hidden.rename(work/label)
        replay=max(abs(x-y) for x,y in zip(b,repeat))
        assert replay<=1e-6,replay
        receipts[label]["stock_render"]={"patch_pixels":len(patch),"changed_patch_pixels_gt_005":sum(x>.005 for x in diff),
            "patch_abs_linear_luma_delta":view.statistics(diff),
            "distant_abs_linear_luma_delta":view.statistics(distant),
            "packed_source_absent_reopen_max_rgb_delta":replay,"geometry_sha256":geometry["sha256"],
            "stock_material_graph_unchanged":True,
            "display_transform":"Standard, fixed -2.5 stops",
            "display_patch_pixels_gt_2_rgb8":visible_pixels}


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--cli",type=Path,required=True)
    parser.add_argument("--baseline-cli",type=Path)
    parser.add_argument("--work",type=Path,required=True)
    a=parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    assert bpy.app.version[:2]==(5,3)
    work=a.work.resolve();work.mkdir()
    receipts=fixture(a.cli.resolve(),a.baseline_cli.resolve() if a.baseline_cli else None,work)
    check_bytes(work,receipts)
    render_compare(work,receipts)
    report={"scope":"real local authored LOD0 static material damage, no captured pressure, mesh fracture or LOD/mip claims",
            "old_executable_compared":bool(a.baseline_cli),"receipts":receipts}
    jwrite(work/"acceptance.json",report)
    print("BLENDER53_LOCAL_DAMAGE_PASS",json.dumps({
        name:{"changes":receipts[name]["changes"],"raw":receipts[name]["stock_glb_raw_readback"],
              "render":receipts[name]["stock_render"]} for name in ("hole","thinning")}),flush=True)


if __name__=="__main__":
    main()
