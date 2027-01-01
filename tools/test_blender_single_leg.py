"""Blender5.3 standard glTF handoff regression; actual CLI packages if --cli.

Synthetic mode checks host transport/rollback with explicitly mocked package
bytes and must not be reported as a production CLI run.
"""
from __future__ import annotations

import argparse
import base64
import copy
import json
import math
from pathlib import Path
from shutil import copytree
import struct
import subprocess
import sys
import tempfile
from unittest.mock import patch
import zlib

import bpy

HERE=Path(__file__).resolve().parent
ROOT=HERE.parent
sys.path.insert(0,str(HERE))
import reachin_single_leg_package as pkg
import import_single_leg_blender as imp
TOPOLOGY="7d13cc5a1549a9c2c48c2515da9b50bf1f425ca513610c13816e2fece4ffe6d4"
# Known positive serde_json default decimal-roundtrip witness from #193.
TINY_DECIMAL=3.374126747608873e-29
ALT_DIMENSIONS={"start_mm":math.nextafter(100.0,math.inf),"length_mm":200.0,
                "circumference_mm":220.34567890123456}


def jwrite(path,obj):
    path.write_text(json.dumps(obj,indent=2,allow_nan=False),encoding="utf-8")


def aref(namespace,kind):
    return {"id":namespace+"/"+kind,"revision":1}


def wardrobe_inputs(product,piece,side):
    key=product["product"]["key"]
    wardrobe={"wardrobe_version":1,"context_product":key,"products":[product],
              "pieces":[{"id":piece,"product":key,"scope":"both","visible":True}],
              "inner_to_outer":[piece]}
    overrides={"version":1,"piece_id":piece,"product":key,"scope":"both","sides":[]}
    for s in ("left","right"):
        overrides["sides"].append(dict(side=s,state="enabled" if side==s else "disabled",
            **{f:{"mode":"inherit"} for f in ("length","material","knit","toe","pattern")}))
    return wardrobe,overrides


def chart_map(ident,rest,side,topology,synthetic=False):
    if synthetic:
        faces=[(0,[0,1,2])]
        edge=[0,1]
    elif side=="left":
        faces=[(5124,[2687,2690,2691]),(5943,[2687,3351,2690])]
        edge=[2687,2690]
    else:
        faces=[(1177,[757,758,759]),(1179,[760,759,758])]
        edge=[758,759]
    def point(needle,fraction,winding,course):
        return {"needle":{"index":needle,"fraction":fraction},"course":{"index":course,"fraction":0.25},
                "u_winding":winding}
    result=dict(version=1,**ident,rest_pattern=rest,body_topology_sha256=topology,
                chart={"chart_id":"authored-ankle-seam","mapping_version":1,"region":"ankle",
                       "course_end":"half_open","start_mm":100.0,"length_mm":200.0,
                       "circumference_mm":220.0,"needle_count":100,"course_count":100},faces=[])
    for i,(face,verts) in enumerate(faces):
        shift=int(side=="right" and i==1)
        corners=[point(99,0.5,shift,10) if v==edge[0] else point(0,0.5,1+shift,12)
                 if v==edge[1] else point(99,0.75,shift,12) if i==0
                 else point(0,0.75,1+shift,10) for v in verts]
        result["faces"].append({"source_triangle":face,"source_vertices":verts,"corners":corners})
    if side=="right":
        # The hosted actual CLI is given noninteger dimensions and the known
        # tiny decimal in every course fraction. A uniform shift in fraction
        # leaves face orientation intact, including the shared chart edge.
        result["chart"].update(ALT_DIMENSIONS)
        for face in result["faces"]:
            for corner in face["corners"]:
                corner["course"]["fraction"]=TINY_DECIMAL
                # Synthetic control only: a genuine near-origin positive U
                # fraction on the unit corner, so zero collapse is testable.
                if synthetic and corner["needle"]["index"]==0:
                    corner["needle"]["fraction"]=TINY_DECIMAL
    return result


def actual_package(cli,root,side):
    ns="fixtures/blender-single-leg-"+side
    piece=ns+"/piece"
    inp=root/("inputs-"+side); inp.mkdir()
    recipe=json.loads((ROOT/"validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee",s_start=0.0,s_end=0.48,open_toe=True)
    recipe["pose"].update(mannequin="cc0_female_standard",preset="relaxed",knee_bend=0.0,
                          hip_shift=0.0,heel_arch=0.0,animate_walk=False)
    recipe["industrial"]["tension"]["contact"]=False
    recipe["export"].update(macro_resolution=256,micro_resolution=64,export_lods=True,optics_v1=True,
                            fit_basis="target_neutral",export_body_squish_morph=False)
    jwrite(inp/"recipe.json",recipe)
    p=subprocess.run([str(cli),"migrate-product","--recipe",str(inp/"recipe.json"),"--namespace",ns],
                     check=True,capture_output=True,text=True,timeout=60)
    product=json.loads(p.stdout)
    ident={"piece_id":piece,"product":product["product"]["key"],"body_asset":product["body"]["key"],"side":side}
    wardrobe,overrides=wardrobe_inputs(product,piece,side)
    jwrite(inp/"wardrobe.json",wardrobe); jwrite(inp/"leg_overrides.json",overrides)
    rest=product["rest_pattern"]["key"]
    jwrite(inp/"chart_map.json",chart_map(ident,rest,side,TOPOLOGY))
    out=root/("actual-"+side)
    p=subprocess.run([str(cli),"single-leg","--wardrobe",str(inp/"wardrobe.json"),
                      "--overrides",str(inp/"leg_overrides.json"),"--chart-map",str(inp/"chart_map.json"),
                      "--out",str(out)],capture_output=True,text=True,timeout=180)
    assert p.returncode==0,(p.stdout,p.stderr)
    assert out.is_dir()
    return out


def chunk(name,data):
    return struct.pack(">I",len(data))+name+data+struct.pack(">I",zlib.crc32(name+data)&0xffffffff)


def png(color):
    return (b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",2,2,8,6,0,0,0))
            +chunk(b"IDAT",zlib.compress((b"\0"+bytes(color)*2)*2))+chunk(b"IEND",b""))


def synthetic_glb(ident,side):
    # Unused prepared vertex 0 proves ID transport survives Blender's index
    # compaction. Distinct source winding and two source triangles.
    pos=[(9.,9.,9.),(0.,0.,0.),(1.,0.,0.),(1.,1.,0.),(0.,1.,0.)]
    uv=[(0.,0.),(0.1,0.15),(0.8,0.21),(0.83,0.79),(0.11,0.87)]
    t=[(3,1,2),(1,3,4)]
    joint=2 if side=="left" else 8
    views=[]; access=[]; binary=bytearray()
    def view(data,target=None):
        binary.extend(b"\0"*(-len(binary)%4)); off=len(binary); binary.extend(data)
        a={"buffer":0,"byteOffset":off,"byteLength":len(data)}
        if target:a["target"]=target
        views.append(a); return len(views)-1
    def stream(rows,fmt,comp,typ,target=None):
        vi=view(b"".join(struct.pack("<"+fmt,*row) for row in rows),target)
        access.append({"bufferView":vi,"componentType":comp,"count":len(rows),"type":typ})
        return len(access)-1
    p=stream(pos,"3f",5126,"VEC3",34962)
    access[p].update(min=[0,0,0],max=[9,9,9])
    n=stream([(0.,0.,1.)]*5,"3f",5126,"VEC3",34962)
    u=stream(uv,"2f",5126,"VEC2",34962)
    j=stream([(joint,0,0,0)]*5,"4H",5123,"VEC4",34962)
    w=stream([(1.,0.,0.,0.)]*5,"4f",5126,"VEC4",34962)
    i=stream([(x,) for tri in t for x in tri],"I",5125,"SCALAR",34963)
    nodes=[]; world=[]
    for k,name in enumerate(pkg.BONES):
        parent=pkg.PARENTS[k]
        tr=(0.,0.,0.) if parent is None else (0.1 if k==2 else -0.1 if k==8 else 0.,0.2,0.0)
        children=[l for l,p0 in enumerate(pkg.PARENTS) if p0==k]
        world.append(tr if parent is None else tuple(a+b for a,b in zip(world[parent],tr)))
        d={"name":name,"translation":tr}
        if children:d["children"]=children
        nodes.append(d)
    ibm=stream([(1,0,0,0,0,1,0,0,0,0,1,0,-x,-y,-z,1) for x,y,z in world],"16f",5126,"MAT4")
    nodes.append({"name":"Stocking_LOD0","mesh":0,"skin":0})
    imgs=[png(c) for c in ((100,60,50,128),(128,128,255,255),(255,128,0,255),(128,120,255,255))]
    images=[{"bufferView":view(raw),"mimeType":"image/png","name":name}
            for raw,name in zip(imgs,("BaseColor","Normal","ORM","MicroDetail_Normal"))]
    binary.extend(b"\0"*(-len(binary)%4))
    material={"name":"MI_Stocking_Procedural","alphaMode":"BLEND","doubleSided":True,
              "pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicRoughnessTexture":{"index":2},
                                      "metallicFactor":0.0,"roughnessFactor":1.0},
              "normalTexture":{"index":1,"scale":1.0},"occlusionTexture":{"index":2,"strength":1.0},
              "extensions":{"KHR_materials_sheen":{"sheenColorFactor":[0.1,0.1,0.1],"sheenRoughnessFactor":0.3},
                            "KHR_materials_clearcoat":{"clearcoatFactor":0.0,"clearcoatRoughnessFactor":0.2},
                            "KHR_materials_anisotropy":{"anisotropyStrength":0.1,"anisotropyRotation":1.570796}},
              "extras":{"reachin_stockings":{"role":"stocking","schema_version":1}}}
    doc={"asset":{"version":"2.0","generator":"ReachinStockings 0.1.0"},
         "extensionsUsed":list(material["extensions"]),"scene":0,
         "scenes":[{"name":"ReachinStockingsScene","nodes":[0,14]}],"nodes":nodes,
         "skins":[{"name":"UE5_MetaHuman_LowerBody","inverseBindMatrices":ibm,"skeleton":0,"joints":list(range(14))}],
         "meshes":[{"name":"Stocking_LOD0","extras":{"reachin_single_leg_v1":ident},
                    "primitives":[{"attributes":{"POSITION":p,"NORMAL":n,"TEXCOORD_0":u,"JOINTS_0":j,"WEIGHTS_0":w},
                                   "indices":i,"material":0}]}],
         "materials":[material],"images":images,"textures":[{"source":k} for k in range(3)]+[{"source":3,"sampler":0}],
         "samplers":[{"magFilter":9729,"minFilter":9729,"wrapS":10497,"wrapT":10497}],
         "buffers":[{"byteLength":len(binary)}],"bufferViews":views,"accessors":access}
    return pkg.pack_glb(doc,bytes(binary)),t


def synthetic_package(root,side):
    ns="synthetic/"+side; piece=ns+"/piece"
    ident={"piece_id":piece,"product":aref(ns,"product"),"body_asset":aref(ns,"body"),"side":side}
    rest=aref(ns,"rest_pattern")
    bundled="builtin_cc0_female_lower"
    product={"version":1,"product":{"key":ident["product"],"data":{"garment_class":"stocking","rest_pattern":rest}},
             "instance":{"data":{"product":ident["product"],"body":ident["body_asset"]}},
             "body":{"key":ident["body_asset"],"data":{"mannequin":"cc0_female_standard","mesh_path":None,
                 "mesh_required":False,"input":None}},"rest_pattern":{"key":rest},
             "export":{"fit_basis":"target_neutral"},
             "pose":{"data":{"preset":"relaxed","knee_bend":0.0,"hip_shift":0.0,"heel_arch":0.0,"animate_walk":False}}}
    wardrobe,overrides=wardrobe_inputs(product,piece,side)
    out=root/("synthetic-"+side); out.mkdir()
    body=b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nf 1 2 3\nf 3 2 4\n"
    count,faces,topology=pkg.body_topology(body)
    mid=dict(ident,bundled_body=bundled,lod=0,source_domain="exclusive_bundled_neutral_bind_leg")
    raw,tris=synthetic_glb(mid,side)
    (out/"body_preview.obj").write_bytes(body); (out/"stocking_lod0.glb").write_bytes(raw)
    jwrite(out/"wardrobe.json",wardrobe); jwrite(out/"leg_overrides.json",overrides)
    cm=chart_map(ident,rest,side,topology,True); jwrite(out/"chart_map.json",cm)
    mlods=[{"lod":i,"file":f"stocking_lod{i}.glb","side":side,
           "export_vertices":5,"export_triangles":2} for i in range(3)]
    manifest=dict(version=1,**ident,bundled_body=bundled,coverage=[0.065,0.48],closed_toe=False,
        effective_fields={},source_domain={"meaning":"synthetic only","side":side,
        "body_vertex_ids":list(range(count)),"body_triangle_ids":list(range(len(faces))),"toe_ridge_vertices":0,"toe_cap_vertices":0},
        body_preview={"file":"body_preview.obj","vertices":count,"triangles":len(faces),"full_reference":True},
        lods=mlods,contact_envelope=None,replay={"wardrobe":"wardrobe.json","leg_overrides":"leg_overrides.json"},
        unsupported=[],chart_reference={"input":"chart_map.json","samples":"chart_samples.json","lod0_only":True})
    if side=="right":
        manifest["chart_retained_lods"]={"file":"chart_retained_lods.json","version":1,
                                        "v1_lod0_reference":"chart_samples.json"}
        # Intentionally not a retained-LOD receipt. The bounded LOD0 reader
        # must not open or claim to validate this supplemental file.
        (out/"chart_retained_lods.json").write_bytes(b"ignored supplemental synthetic data")
    jwrite(out/"single_leg_manifest.json",manifest)
    ch=cm["chart"]
    ci={"piece_id":piece,"side":side,"chart_id":ch["chart_id"],"region":"ankle","mapping_version":1}
    # A synthetic stand-in explicitly emulates the one-ULP producer
    # discrepancy, without claiming it is an actual Rust parser run.
    checked_dims={k:math.nextafter(ch[k],math.inf) if side=="right" else ch[k]
                  for k in ALT_DIMENSIONS}
    if side=="right":
        # A continuous mm dimension may land exactly on an integral-valued
        # f64 on one side of a one-ULP decimal decode, in either direction.
        checked_dims["start_mm"]=100.0
    checked={"identity":ci,"rest_pattern":rest,"rest":{"dimensions":{"region":"ankle",**checked_dims},
             "needles":100,"courses":100},"course_end":"half_open"}
    corners=[]
    f=cm["faces"][0]
    for k,v in enumerate(f["corners"]):
        needle,course=copy.deepcopy(v["needle"]),copy.deepcopy(v["course"])
        if side=="right":
            for value in (needle,course):
                if value["fraction"]==TINY_DECIMAL:
                    value["fraction"]=math.nextafter(value["fraction"],math.inf)
        uv=[(needle["index"]+needle["fraction"])/100,(course["index"]+course["fraction"])/100]
        address={"schema_version":1,"chart":ci,"rest_pattern":rest,"needle_count":100,"course_count":100,
                 "needle":needle,"course":course}
        bary=[float(i==k) for i in range(3)]
        corners.append({"output_vertex":tris[0][k],"barycentric":bary,
                        "sample":{"reference":{"address":address,"u_winding":v["u_winding"]},
                                  "canonical_uv":uv,"declared_rest_mm":[checked_dims["circumference_mm"]*uv[0],
                                  checked_dims["start_mm"]+checked_dims["length_mm"]*uv[1]]}})
    lods=[{"lod":0,"file":"stocking_lod0.glb","glb_sha256":pkg.sha(raw),"status":"sparse_mapped",
           "total_triangles":2,"mapped_triangles":1,"unprovided_triangles":1,
           "triangles":[{"output_triangle":0,"source_triangle":0,"source_vertices":f["source_vertices"],"corners":corners}]}]
    for i in (1,2):
        lods.append({"lod":i,"file":f"stocking_lod{i}.glb","status":"unavailable_lod",
                     "reason":"lod_collapse_reference_not_implemented","total_triangles":2,"mapped_triangles":0})
    receipt=dict(version=1,**ident,rest_pattern=rest,body_topology_sha256=topology,chart=checked,lods=lods)
    for key,name in (("wardrobe_sha256","wardrobe.json"),("leg_overrides_sha256","leg_overrides.json"),("chart_map_sha256","chart_map.json")):
        receipt[key]=pkg.sha((out/name).read_bytes())
    jwrite(out/"chart_samples.json",receipt)
    return out


def check_owner(collection,package):
    assert len(collection.objects)==2
    mesh=next(o for o in collection.objects if o.type=="MESH")
    arm=next(o for o in collection.objects if o.type=="ARMATURE")
    assert collection[imp.OWNER]==mesh[imp.OWNER]==arm[imp.OWNER]
    assert mesh["reachin_single_leg_side"]==package.identity["side"]
    meta=json.loads(bpy.data.texts[mesh[imp.META]].as_string())
    assert meta["owner"]==collection[imp.OWNER] and meta["schema"]==pkg.SCHEMA
    assert meta["file_sha256"]==package.file_hashes and meta["lod0_package_sha256"]==package.package_sha256
    for key,name in (("chart_map_base64","chart_map.json"),("chart_samples_base64","chart_samples.json")):
        assert base64.b64decode(meta[key],validate=True)==package.raw[name]
        assert pkg.sha(base64.b64decode(meta[key],validate=True))==package.file_hashes[name]
    m=mesh.data
    attr=m.attributes
    assert len(m.uv_layers)==1 and m.uv_layers.active.name==meta["render_uv"] and m.uv_layers.active.active_render
    assert len(m.polygons)==len(package.triangles)
    ids=[int(v.value) for v in attr[pkg.ID_ATTR].data]
    assert len(ids)==len(set(ids))
    assert set(ids)=={i for t in package.triangles for i in t}
    mapped=0; unmapped=0; seen=set()
    for face in m.polygons:
        for l in face.loop_indices:
            oi=attr["reachin_output_triangle"].data[l].value
            ci=attr["reachin_output_corner"].data[l].value
            assert (oi,ci) not in seen; seen.add((oi,ci))
            original=ids[m.loops[l].vertex_index]
            assert original==package.triangles[oi][ci]
            u,v=m.uv_layers.active.uv[l].vector
            gu,gv=package.uv[original]
            assert abs(u-gu)<=2e-6 and abs(v-(1-gv))<=2e-6
            valid=attr["reachin_chart_valid"].data[l].value
            assert bool(valid)==(oi in package.mapped)
            if valid:
                mapped+=1
                rec=package.mapped[oi]; corner=rec["corners"][ci]
                assert attr["reachin_chart_source_face"].data[l].value==rec["source_triangle"]
                b=corner["barycentric"]
                expected_source_corner=b.index(1.0) if b.count(1.0)==1 and b.count(0.0)==2 else -1
                assert attr["reachin_chart_source_corner"].data[l].value==expected_source_corner
                cuv=attr["reachin_chart_uv"].data[l].vector
                assert max(abs(cuv[k]-corner["sample"]["canonical_uv"][k]) for k in (0,1))<=1e-6
                assert max(abs(attr["reachin_chart_source_barycentric"].data[l].vector[k]-b[k]) for k in range(3))<=1e-6
            else:
                unmapped+=1
                assert attr["reachin_chart_source_face"].data[l].value==-1
                assert attr["reachin_chart_source_corner"].data[l].value==-1
                assert tuple(attr["reachin_chart_uv"].data[l].vector)==(0.0,0.0,0.0)
    assert mapped==3*len(package.mapped) and unmapped==3*(len(package.triangles)-len(package.mapped)) and unmapped>0
    assert len(seen)==3*len(package.triangles)
    bpy.context.view_layer.update()
    for v in m.vertices:
        x,y,z=package.positions[ids[v.index]]
        assert max(abs(a-b) for a,b in zip(mesh.matrix_world@v.co,(x,-z,y)))<=4e-6
        got={mesh.vertex_groups[g.group].name:float(g.weight) for g in v.groups if g.weight>0}
        want=package.skin_weights[ids[v.index]]
        assert set(got)==set(want) and max(abs(got[k]-want[k]) for k in want)<=2e-6
    imp.check_skin_rest(arm,package)
    mods=[x for x in mesh.modifiers if x.type=="ARMATURE"]
    assert len(mods)==1 and mods[0].object==arm
    material=m.materials[0]
    imp.check_standard_roles(material,package)
    bsdf=next(n for n in material.node_tree.nodes if n.type=="BSDF_PRINCIPLED")
    assert all(bsdf.inputs[k].is_linked for k in ("Base Color","Alpha","Roughness","Normal"))
    images=[n.image for n in material.node_tree.nodes if n.type=="TEX_IMAGE" and n.image is not None]
    assert all(i.packed_file is not None for i in images)
    assert set(package.png_hashes)<={pkg.sha(i.packed_file.data) for i in images}
    assert all(mesh[k]==collection[k] for k in imp.PROPERTIES)
    return {"side":package.identity["side"],"polygons":len(m.polygons),"mapped":mapped,"unmapped":unmapped,
            "prepared_vertices":len(package.positions),"imported_vertices":len(m.vertices),"packed_images":len(images)}


def unchanged(path,package):
    assert all(pkg.sha((path/name).read_bytes())==h for name,h in package.file_hashes.items())


def snapshot():
    return imp.snapshots(),tuple(o.name for o in bpy.context.selected_objects),bpy.context.view_layer.objects.active


def failures(root,path,package):
    # Input-only corrupted packages: no imported datatype or .blend output.
    def negative(label,mutation,reason=None):
        bad=root/("bad-"+label); copytree(path,bad)
        mutation(bad)
        destination=root/("must-not-exist-"+label+".blend")
        prior=snapshot()
        try:
            imp.import_package(bad,out=destination)
        except Exception as exc:
            if reason is not None: assert reason in str(exc),(label,str(exc))
        else:
            raise AssertionError("accepted "+label)
        assert not destination.exists()
        assert snapshot()==prior,label

    def receipt_mutate(f,fun):
        p=f/"chart_samples.json"; data=json.loads(p.read_text()); fun(data); jwrite(p,data)
    negative("missing",lambda f:(f/"chart_map.json").rename(f/"chart_map.missing"))
    negative("stalehash",lambda f:(f/"chart_map.json").write_bytes((f/"chart_map.json").read_bytes()+b" "))
    negative("wrongside",lambda f:receipt_mutate(f,lambda r:r.update(side="right" if package.identity["side"]=="left" else "left")))
    def duplicate(r):
        lod=r["lods"][0]
        lod["triangles"].insert(0,copy.deepcopy(lod["triangles"][0]))
        lod["mapped_triangles"]+=1; lod["unprovided_triangles"]-=1
    negative("duplicate",lambda f:receipt_mutate(f,duplicate))
    def reverse(r):
        t=r["lods"][0]["triangles"][0]
        t["source_vertices"].reverse(); t["corners"].reverse()
    negative("reversed",lambda f:receipt_mutate(f,reverse))
    negative("reversed-prepared",lambda f:receipt_mutate(f,lambda r:r["lods"][0]["triangles"][0]["corners"].reverse()))
    negative("corner",lambda f:receipt_mutate(f,lambda r:r["lods"][0]["triangles"][0]["corners"][0].update(output_vertex=len(package.positions))))
    negative("missing-corner",lambda f:receipt_mutate(f,lambda r:r["lods"][0]["triangles"][0]["corners"].pop()))
    def phase(r):
        r["lods"][0]["triangles"][0]["corners"][0]["sample"]["reference"]["u_winding"]+=1
    negative("wrong-phase",lambda f:receipt_mutate(f,phase))
    negative("stale-glb",lambda f:(f/"stocking_lod0.glb").write_bytes((f/"stocking_lod0.glb").read_bytes()+b" "))
    def duplicate_map_key(f):
        p=f/"chart_map.json"; data=p.read_text()
        p.write_text('{"version":1,'+data[1:],encoding="utf-8")
        receipt_mutate(f,lambda r:r.update(chart_map_sha256=pkg.sha(p.read_bytes())))
    negative("duplicate-map-key",duplicate_map_key)
    prior=snapshot()
    try:
        imp.import_package(path,expected_sha256="0"*64,out=root/"must-not-exist-pinned.blend")
    except ValueError as exc:
        assert "caller-pinned package hash mismatch" in str(exc)
    else:
        raise AssertionError("accepted wrong caller-pinned package hash")
    assert snapshot()==prior and not (root/"must-not-exist-pinned.blend").exists()

    def rehashed_glb(f,mutate):
        p=f/"stocking_lod0.glb"
        d,b=pkg.unpack_glb(p.read_bytes())
        mutate(d)
        p.write_bytes(pkg.pack_glb(d,b))
        receipt_mutate(f,lambda r:r["lods"][0].update(glb_sha256=pkg.sha(p.read_bytes())))
    def mat(d): return d["materials"][0]
    malformed=[
        ("bool-texture-index",lambda d:mat(d)["pbrMetallicRoughness"]["baseColorTexture"].update(index=False),"standard texture bindings changed"),
        ("float-normal-index",lambda d:mat(d)["normalTexture"].update(index=1.0),"invalid integer"),
        ("float-component",lambda d:d["accessors"][0].update(componentType=5126.0),"invalid integer"),
        ("float-target",lambda d:d["bufferViews"][0].update(target=34962.0),"invalid generated view target"),
        ("bad-sampler-enum",lambda d:d["samplers"][0].update(wrapT=33071),"unsupported generated sampler enum"),
        ("float-sampler-index",lambda d:d["textures"][3].update(sampler=0.0),"unsupported image mapping or sampler index"),
        ("anisotropy-range",lambda d:mat(d)["extensions"]["KHR_materials_anisotropy"].update(anisotropyStrength=100),"invalid standard material unit value"),
        ("anisotropy-angle",lambda d:mat(d)["extensions"]["KHR_materials_anisotropy"].update(anisotropyRotation=-30.0),"unsupported generated anisotropy angle"),
        ("sheen-range",lambda d:mat(d)["extensions"]["KHR_materials_sheen"].update(sheenColorFactor=[1.1,0.1,0.1]),"invalid standard material unit value"),
        ("coat-range",lambda d:mat(d)["extensions"]["KHR_materials_clearcoat"].update(clearcoatFactor=-0.01),"invalid standard material unit value"),
    ]
    for label,mutate,reason in malformed:
        negative(label,lambda f,mutate=mutate:rehashed_glb(f,mutate),reason)
    negative("bad-retained-link",lambda f:(lambda p,m: jwrite(p,dict(m,chart_retained_lods={"file":"../chart_retained_lods.json","version":1,"v1_lod0_reference":"chart_samples.json"})))(
        f/"single_leg_manifest.json",json.loads((f/"single_leg_manifest.json").read_text())),"unsupported retained-LOD manifest link")

    # Force an actual import of a tampered temporary transport (reverse one
    # polygon) after a valid preflight. Geometry validation must abort and
    # remove only newly created datablocks, including packed textures.
    original=imp.verified_clone
    def reversed_clone(p):
        d,b=pkg.unpack_glb(original(p))
        prim=d["meshes"][0]["primitives"][0]
        bv=d["bufferViews"][d["accessors"][prim["indices"]]["bufferView"]]
        offset=bv["byteOffset"]; data=bytearray(b)
        a,b_=struct.unpack_from("<II",data,offset)
        struct.pack_into("<II",data,offset,b_,a)
        return pkg.pack_glb(d,bytes(data))
    dest=root/"must-not-exist-rollback.blend"
    prior=snapshot()
    with patch.object(imp,"verified_clone",side_effect=reversed_clone):
        try:
            imp.import_package(path,expected_sha256=package.package_sha256,out=dest)
        except ValueError as e:
            assert "reversed imported source triangle" in str(e),str(e)
        else:
            raise AssertionError("accepted reversed temporary transport")
    assert not dest.exists() and snapshot()==prior,"post-import rollback failed"


def ulps(a,b):
    bits=lambda x:struct.unpack("<Q",struct.pack("<d",float(x)))[0]
    return abs(bits(a)-bits(b))


def precision_controls(root,right,rp,mode):
    mapdoc=json.loads(rp.raw["chart_map.json"])
    receipt=json.loads(rp.raw["chart_samples.json"])
    dims=receipt["chart"]["rest"]["dimensions"]
    assert all(mapdoc["chart"][k]==ALT_DIMENSIONS[k] for k in ALT_DIMENSIONS)
    dim_diffs=[ulps(mapdoc["chart"][k],dims[k]) for k in ALT_DIMENSIONS]
    by_source={f["source_triangle"]:f for f in mapdoc["faces"]}
    unit_diffs=[]
    for entry in receipt["lods"][0]["triangles"]:
        for corner in entry["corners"]:
            b=corner["barycentric"]
            if b.count(1.0)!=1 or b.count(0.0)!=2:continue
            raw=by_source[entry["source_triangle"]]["corners"][b.index(1.0)]
            ad=corner["sample"]["reference"]["address"]
            assert raw["course"]["fraction"]==TINY_DECIMAL
            assert ad["course"]["fraction"]>0 and ad["course"]["index"]==raw["course"]["index"]
            unit_diffs.append(ulps(raw["course"]["fraction"],ad["course"]["fraction"]))
    assert unit_diffs and max(unit_diffs)<=2 and max(dim_diffs)<=2
    if mode=="synthetic":
        assert max(unit_diffs)==max(dim_diffs)==1,"emulated decoder discrepancy must be real"
        raw=mapdoc["chart"]
        assert not raw["start_mm"].is_integer() and dims["start_mm"].is_integer()
        assert raw["length_mm"].is_integer() and not dims["length_mm"].is_integer()
        assert ulps(raw["start_mm"],dims["start_mm"])==ulps(raw["length_mm"],dims["length_mm"])==1
    # Optional exact #283 link is nonconsuming, including when the additional
    # bytes are absent or deliberately not a receipt. This does not pretend
    # to have parsed/imported higher LODs.
    optional=root/"optional-link-check"
    copytree(right,optional)
    p=optional/"single_leg_manifest.json"; manifest=json.loads(p.read_text())
    manifest["chart_retained_lods"]={"file":"chart_retained_lods.json","version":1,"v1_lod0_reference":"chart_samples.json"}
    jwrite(p,manifest)
    supplement=optional/"chart_retained_lods.json"
    if supplement.exists(): supplement.unlink()
    without=pkg.inspect_package(optional)
    supplement.write_bytes(b"synthetic ignored supplemental content, not LOD receipt")
    with_bytes=pkg.inspect_package(optional)
    assert without.package_sha256==with_bytes.package_sha256
    assert without.file_hashes==with_bytes.file_hashes and "chart_retained_lods.json" not in with_bytes.raw
    assert without.mapped==rp.mapped and without.raw["stocking_lod0.glb"]==rp.raw["stocking_lod0.glb"]
    # Positive near-origin synthetic fixture with true one-ULP differences.
    # Hosted actual mode separately makes this same controlled synthetic case;
    # it does not claim the real CLI source produces a near-origin tiny U.
    precise=right if mode=="synthetic" else synthetic_package(root,"right")
    control=pkg.inspect_package(precise)
    def edit_receipt(label,mutate,reason):
        path=root/("decimal-bad-"+label); copytree(precise,path)
        p=path/"chart_samples.json"; r=json.loads(p.read_text())
        mutate(r); jwrite(p,r)
        prior=snapshot(); out=root/("must-not-exist-decimal-"+label+".blend")
        try:
            imp.import_package(path,out=out)
        except ValueError as exc:
            assert reason in str(exc),(label,str(exc))
        else:
            raise AssertionError("accepted decimal negative "+label)
        assert snapshot()==prior and not out.exists(),label
    def tiny_origin_corner(r):
        for t in r["lods"][0]["triangles"]:
            for k in t["corners"]:
                ad=k["sample"]["reference"]["address"]
                if k["barycentric"].count(1.0)==1 and ad["needle"]["index"]==0 and 0<ad["needle"]["fraction"]<1e-20:
                    return k
        raise AssertionError("missing positive near-origin unit corner")
    positive=tiny_origin_corner(json.loads(control.raw["chart_samples.json"]))
    assert positive["sample"]["canonical_uv"][0]>0 and positive["sample"]["declared_rest_mm"][0]>0
    def collapse(r):
        k=tiny_origin_corner(r)
        k["sample"]["reference"]["address"]["needle"]["fraction"]=0.0
        k["sample"]["canonical_uv"][0]=0.0
        k["sample"]["declared_rest_mm"][0]=0.0
    edit_receipt("zero-address",collapse,"exact source vertex address mismatch")
    def collapse_readback(r):
        k=tiny_origin_corner(r)
        k["sample"]["canonical_uv"][0]=0.0
        k["sample"]["declared_rest_mm"][0]=0.0
    edit_receipt("zero-readback",collapse_readback,"inconsistent mapped canonical UV or declared mm")
    def exceeded(r):
        authored=json.loads(control.raw["chart_map.json"])["chart"]["start_mm"]
        bad=authored
        for _ in range(3): bad=math.nextafter(bad,math.inf)
        assert ulps(authored,bad)==3
        r["chart"]["rest"]["dimensions"]["start_mm"]=bad
    edit_receipt("three-ulp",exceeded,"checked chart dimensions/count mismatch")
    return {"max_checked_dimension_ulp":max(dim_diffs),"max_unit_fraction_ulp":max(unit_diffs),
            "unit_decimal_samples":len(unit_diffs),"optional_retained_link_only":True,"precision_negatives":3}


def zone_witness(cli, root):
    # Discover an actual survivor just as exact_zone_bands_cli does. Never
    # substitute a nearby face or assume LOD0 ordinals survive decimation.
    fans = json.loads((ROOT/"validation/chart-retained-lods-v1/interior-faces.json").read_bytes())
    for side in ("left", "right"):
        inp = root/("inputs-"+side)
        chart = json.loads((inp/"chart_map.json").read_bytes())
        chart["chart"].update(start_mm=100., length_mm=200., circumference_mm=220.)
        chart["faces"] = fans[side]
        path = root/("fans-"+side+".json")
        jwrite(path, chart)
        cmd = [str(cli), "single-leg", "--wardrobe", str(inp/"wardrobe.json"),
               "--overrides", str(inp/"leg_overrides.json"), "--chart-retained-lods", "--chart-map"]
        probe = root/("probe-"+side)
        subprocess.run([*cmd, str(path), "--out", str(probe)], check=True, timeout=60)
        levels = json.loads((probe/"chart_retained_lods.json").read_bytes())["lods"]
        kept = [{f["source_triangle"] for f in level["faces"]
                 if f["status"] == "retained" and f["output_triangle"] != f["lod0_triangle"]}
                for level in levels]
        for face in fans[side]:
            if face["source_triangle"] in kept[0] & kept[1]:
                chart["faces"] = [face]
                face["corners"] = [{"needle": {"index": x, "fraction": .25},
                                    "course": {"index": y, "fraction": .25}, "u_winding": 0}
                                   for x, y in ((10, 10), (11, 10), (10, 11))]
                return cmd, chart
    raise AssertionError("no retained interior zone witness")


def zone_roughness(material, orm):
    bsdf, = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    socket = bsdf.inputs["Roughness"]
    assert imp.upstream_packed_images(socket) == {orm}
    link, = socket.links
    factor = 1.
    if link.from_node.type == "MATH":
        node = link.from_node
        assert node.operation == "MULTIPLY"
        linked, = [s for s in node.inputs[:2] if s.is_linked]
        factor, = [s.default_value for s in node.inputs[:2] if not s.is_linked]
        link, = linked.links
    assert link.from_node.type == "SEPARATE_COLOR" and link.from_socket == link.from_node.outputs[1]
    return factor


def zone_import(path, base, binary, record, painted):
    # Import the unmodified file. Check every ordered corner against the
    # baseline stream, allowing vertex duplication at primitive boundaries.
    before = {o.as_pointer() for o in bpy.data.objects}
    result = bpy.ops.import_scene.gltf(filepath=str(path), merge_vertices=False,
                                       import_pack_images=True, disable_bone_shape=True)
    assert result == {"FINISHED"}
    obj, = [o for o in bpy.data.objects if o.type == "MESH" and o.as_pointer() not in before]
    bpy.context.view_layer.update()
    mesh = obj.data
    primitive, = base["meshes"][0]["primitives"]

    def stream(index, fmt):
        acc = base["accessors"][index]
        view = base["bufferViews"][acc["bufferView"]]
        size = struct.calcsize(fmt)
        assert view.get("byteStride", size) == size
        start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
        return list(struct.iter_unpack(fmt, binary[start:start + size*acc["count"]]))

    vertices = stream(primitive["attributes"]["POSITION"], "<3f")
    indices = [i for i, in stream(primitive["indices"], "<I")]
    target = record["output_triangle"]
    assert indices[3*target:3*target+3] == [c["output_vertex"] for c in record["corners"]]
    assert len(indices) == 3*len(mesh.polygons) > 3
    pbr = base["materials"][0]["pbrMetallicRoughness"]
    texture = base["textures"][pbr["metallicRoughnessTexture"]["index"]]
    view = base["bufferViews"][base["images"][texture["source"]]["bufferView"]]
    start = view.get("byteOffset", 0)
    orm = pkg.sha(binary[start:start+view["byteLength"]])
    factors = [zone_roughness(mat, orm) for mat in mesh.materials]
    assert sorted(factors) == ([.53125, 1.] if painted else [1.])
    for i, poly in enumerate(mesh.polygons):
        assert factors[poly.material_index] == (.53125 if painted and i == target else 1.), i
        assert len(poly.vertices) == 3
        for k, v in enumerate(poly.vertices):
            x, y, z = vertices[indices[3*i+k]]
            actual = obj.matrix_world @ mesh.vertices[v].co
            assert all(abs(a-b) <= 4e-6 for a, b in zip(actual, (x, -z, y))), (i, k)


def actual_zone(cli, root):
    assert bpy.app.version[:2] == (5, 3)
    cmd, chart = zone_witness(cli, root)
    path, spec = root/"finish.json", root/"bands.json"
    bands = [{"craft": {"id": name, "revision": 1}, "start_course": start, "courses": 4,
              "feather_courses": 2., "roughness_factor": value}
             for name, start, value in (("low", 9, .5), ("high", 10, .25))]

    def export(name, region, enabled):
        chart["chart"]["region"] = region
        jwrite(path, chart)
        jwrite(spec, dict(version=1, chart_map_sha256=pkg.sha(path.read_bytes()),
                          nominal_cotton_tex=20., diameter_mm=.15, bands=bands))
        out = root/name
        args = ["--zone-bands", str(spec)] if enabled else []
        result = subprocess.run([*cmd, str(path), *args, "--out", str(out)],
                                text=True, capture_output=True, timeout=60)
        if region == "calf":
            assert result.returncode and "only knee or ankle" in result.stderr and not out.exists()
        else:
            assert result.returncode == 0, result.stderr
        return out

    export("unsupported", "calf", True)
    off = export("plain", "ankle", False)
    on = export("zoned", "ankle", True)
    assert not list(off.glob("zone_*"))
    pkg.inspect_package(off)
    try:
        pkg.inspect_package(on)
    except ValueError as exc:
        assert "unknown/missing single-leg manifest fields" in str(exc), str(exc)
    else:
        raise AssertionError("managed reader accepted zone extension")
    plain, zone = off/"stocking_lod2.glb", on/"zone_lod2.glb"
    for name in (plain.name, "chart_samples.json", "chart_retained_lods.json"):
        assert (off/name).read_bytes() == (on/name).read_bytes()
    receipt = json.loads((on/"zone_receipt.json").read_bytes())
    face, = receipt["faces"]
    source, = chart["faces"]
    level = json.loads((off/"chart_retained_lods.json").read_bytes())["lods"][1]
    record, = level["faces"]
    assert level["lod"] == 2 and level["glb_sha256"] == pkg.sha(plain.read_bytes())
    assert record["status"] == "retained" and record["source_vertices"] == source["source_vertices"]
    assert record["source_triangle"] == source["source_triangle"] == face["source_triangle"]
    assert record["output_triangle"] == face["triangles"][2] != record["lod0_triangle"]
    assert receipt["outputs"][2]["sha256"] == pkg.sha(zone.read_bytes())
    assert face["roughness_factor"] == .53125
    base, binary = pkg.unpack_glb(plain.read_bytes())
    zone_import(plain, base, binary, record, False)
    zone_import(zone, base, binary, record, True)
    return {"side": chart["side"], "source": face["source_triangle"],
            "lod2": record["output_triangle"], "roughness_factor": .53125}


def run(mode,root,cli):
    left=actual_package(cli,root,"left") if mode=="actual" else synthetic_package(root,"left")
    right=actual_package(cli,root,"right") if mode=="actual" else synthetic_package(root,"right")
    lp=pkg.inspect_package(left); rp=pkg.inspect_package(right)
    assert lp.identity["piece_id"]!=rp.identity["piece_id"] and lp.package_sha256!=rp.package_sha256
    # Keep an unrelated object/selected context to verify no overwrite.
    marker=bpy.data.objects.new("unrelated-preserve",None)
    bpy.context.scene.collection.objects.link(marker)
    for o in bpy.context.selected_objects:o.select_set(False)
    marker.select_set(True); bpy.context.view_layer.objects.active=marker
    prior=snapshot()
    a,ra=imp.import_package(left,expected_sha256=lp.package_sha256)
    assert bpy.context.view_layer.objects.active==marker
    assert prior[0]["objects"]<=snapshot()[0]["objects"]
    b,rb=imp.import_package(right,expected_sha256=rp.package_sha256)
    assert a[imp.OWNER]!=b[imp.OWNER]
    sa=check_owner(a,lp); sb=check_owner(b,rp)
    unchanged(left,lp); unchanged(right,rp)
    failures(root,left,lp)
    precision=precision_controls(root,right,rp,mode)
    # Re-import the exact package: independent owner, no old graph replacement.
    again,rc=imp.import_package(left,expected_sha256=lp.package_sha256)
    assert rc["owner"]!=ra["owner"] and check_owner(again,lp)==sa
    # Hide one owner and remove its objects/collection; other stays valid.
    again.hide_render=True
    assert not a.hide_render and not b.hide_render and check_owner(b,rp)==sb
    for o in list(again.objects): bpy.data.objects.remove(o,do_unlink=True)
    bpy.data.collections.remove(again,do_unlink=True)
    assert check_owner(a,lp)==sa and check_owner(b,rp)==sb
    names=(a.name,b.name)
    save=root/"reopen.blend"; imp.save_new(save)
    # Original packages unavailable on reopen; embedded source receipts and
    # packed standard images must carry all used data.
    left.rename(root/"unavailable-left"); right.rename(root/"unavailable-right")
    assert not left.exists() and not right.exists()
    assert bpy.ops.wm.open_mainfile(filepath=str(save))=={"FINISHED"}
    assert check_owner(bpy.data.collections[names[0]],lp)==sa
    assert check_owner(bpy.data.collections[names[1]],rp)==sb
    assert bpy.data.objects.get("unrelated-preserve") is not None
    unchanged(root/"unavailable-left",lp); unchanged(root/"unavailable-right",rp)
    zone = actual_zone(cli, root) if mode == "actual" else None
    prefix="BLENDER_SINGLE_LEG_ACTUAL_PASS" if mode=="actual" else "BLENDER_SINGLE_LEG_SYNTHETIC_PASS"
    print(prefix+" "+json.dumps({"left":sa,"right":sb,"negative_preflight":26,
          "post_import_rollback":1,"repeat":True,"reopen":True,"mode":mode,"precision":precision,"zone":zone},sort_keys=True))


def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--cli",type=Path)
    ap.add_argument("--work",type=Path)
    args=ap.parse_args(sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else [])
    mode="actual" if args.cli else "synthetic"
    if args.work:
        args.work.mkdir(parents=True,exist_ok=False)
        run(mode,args.work,args.cli.resolve() if args.cli else None)
    else:
        with tempfile.TemporaryDirectory(prefix="reachin-blender-single-leg-test-") as work:
            run(mode,Path(work),args.cli.resolve() if args.cli else None)


if __name__=="__main__":
    main()
