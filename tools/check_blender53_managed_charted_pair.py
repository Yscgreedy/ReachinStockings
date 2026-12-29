"""Installed production charted-pair V1 static OpticsV1 delivery.

The direct outputs use only the generated graph and exact retained neutral
packages. One isolated diagnostic material-copy ablation disables the angular
opacity connection; it is not a production output.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from array import array
from pathlib import Path
import runpy
import shutil
import struct
import sys
import zlib
from unittest.mock import patch

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
# Helper imports are delayed until AFTER the packaged addon is installed;
# their historical source-only coupon imports must not shadow the installed addon.
ROOT = Path(__file__).resolve().parents[1]
DOMAINS = ("left", "right", "shared_transition")
VISUAL_NAMES = (*DOMAINS, "background")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def inventory():
    kinds = ("objects", "meshes", "materials", "images", "node_groups", "collections",
             "armatures", "curves", "cameras", "lights", "texts")
    return {name: sorted(x.as_pointer() for x in getattr(bpy.data, name)) for name in kinds}


def install(work, lib):
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(ROOT / "plugins/blender/build_zip.py"))["build_zip"](work / "addon.zip", lib)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, charted_pair
    actual, loaded, _ = abi.load_library()
    assert sha(loaded.read_bytes()) == sha(lib.read_bytes())
    return abi, charted_pair, actual


def glb_streams(path):
    """Independent file-format readback (not production importer helper)."""
    raw = path.read_bytes()
    jlen = struct.unpack_from("<I", raw, 12)[0]
    doc = json.loads(raw[20:20+jlen])
    binary = raw[28+jlen:]
    def read(index, fmt):
        a = doc["accessors"][index]
        v = doc["bufferViews"][a["bufferView"]]
        offset = v["byteOffset"]
        return list(struct.iter_unpack(fmt,binary[offset:offset+v["byteLength"]]))
    p = doc["meshes"][0]["primitives"]
    names = p[0]["attributes"]
    attrs = {key: read(names[key], fmt) for key,fmt in (
        ("POSITION","<3f"), ("NORMAL","<3f"), ("TEXCOORD_0","<2f"),
        ("TANGENT","<4f"), ("JOINTS_0","<4H"), ("WEIGHTS_0","<4f"),
    )}
    domains = [read(x["indices"],"<3I") for x in p]
    return doc, attrs, domains


def png_oracle(png):
    # Independent generated 8-bit noninterlaced RGB(A) decoder for actual QA.
    assert png[:8]==b"\x89PNG\r\n\x1a\n"
    pos=8; payload=[]; size=None
    while pos<len(png):
        length,kind=struct.unpack_from(">I4s",png,pos)
        data=png[pos+8:pos+8+length]
        assert zlib.crc32(kind+data)==struct.unpack_from(">I",png,pos+8+length)[0]
        pos+=12+length
        if kind==b"IHDR":
            w,h,depth,ctype,comp,filt,inter=struct.unpack(">IIBBBBB",data)
            assert depth==8 and ctype in (2,6) and comp==filt==inter==0 and w==h and 64<=w<=1024
            channels=3 if ctype==2 else 4
            size=(w,h,channels)
        elif kind==b"IDAT":payload.append(data)
        elif kind==b"IEND":assert pos==len(png);break
    w,h,channels=size; stride=w*channels
    inflated=zlib.decompress(b"".join(payload))
    assert len(inflated)==h*(stride+1)
    prev=bytearray(stride); result=[]
    for y in range(h):
        start=y*(stride+1)
        mode=inflated[start]; row=bytearray(inflated[start+1:start+1+stride])
        assert 0<=mode<=4
        if mode:
            for i in range(stride):
                a=row[i-channels] if i>=channels else 0
                b=prev[i]; c=prev[i-channels] if i>=channels else 0
                if mode==1: v=a
                elif mode==2: v=b
                elif mode==3: v=(a+b)//2
                else:
                    q=a+b-c; pa,pb,pc=abs(q-a),abs(q-b),abs(q-c)
                    v=a if pa<=pb and pa<=pc else (b if pb<=pc else c)
                row[i]=(row[i]+v)&255
        result.append(row);prev=row
    return size,b"".join(result)


def encoded_png_readback(glb, doc, textures):
    raw=glb.read_bytes(); n=struct.unpack_from("<I",raw,12)[0]
    binary=raw[28+n:]
    for i,mat in enumerate(doc["materials"]):
        bindings=mat["extras"]["reachin_stockings"]["texture_bindings"]
        for file_key,host_key in (
            ("base_color","base_color"),("normal","normal"),("orm","orm"),
            ("micro_normal","micro_detail_normal"),("optics","optics_v1")):
            image=doc["images"][doc["textures"][bindings[file_key]["texture"]]["source"]]
            view=doc["bufferViews"][image["bufferView"]]
            start=view["byteOffset"]
            size,pixels=png_oracle(binary[start:start+view["byteLength"]])
            t=textures[i][host_key]
            assert size==(t["width"],t["height"],t["channels"]) and pixels==t["bytes"],(i,file_key)


def raw_pixels(image, channels):
    w, h = map(int, image.size)
    data = array("f",[0.]) * (w*h*4)
    image.pixels.foreach_get(data)
    assert all(math.isfinite(x) and 0 <= x <= 1 for x in data)
    rows = []
    for y in range(h-1,-1,-1):  # Blender bottom-up, exact retained file-order pixels.
        row = data[4*w*y:4*w*(y+1)]
        rows.append(bytes(round(255*x) for i,x in enumerate(row) if i % 4 < channels))
    return b"".join(rows)


def read_material(mat, expected, textures, cp, domain):
    proof = json.loads(mat[cp.MAT_META])
    assert proof["domain"] == domain
    assert proof["source_draw_indices_sha256"] == expected["render_indices_sha256"]
    nodes = mat.node_tree.nodes
    bsdf, = [n for n in nodes if n.bl_idname == "ShaderNodeBsdfPrincipled"]
    opacity, = bsdf.inputs["Alpha"].links
    group = opacity.from_node
    assert group.bl_idname == "ShaderNodeGroup" and opacity.from_socket.name == "Opacity"
    assert bsdf.inputs["Transmission Weight"].default_value == 0 and not bsdf.inputs["Transmission Weight"].is_linked
    assert group.inputs["Baked Alpha"].links[0].from_socket.name == "Alpha"
    assert group.inputs["Fresnel Beta"].default_value > 0
    assert abs(group.inputs["Min Cosine"].default_value - .09) < 1e-6
    assert group.inputs["UV"].links[0].from_node.uv_map == "UVMap"
    assert bsdf.inputs["Tangent"].links[0].from_node.uv_map == "UVMap"
    optics, = [n for n in group.node_tree.nodes if n.bl_idname == "ShaderNodeTexImage"]
    assert optics.extension == "REPEAT"
    images = {"optics_v1": optics.image}
    for key,label in (
        ("base_color","BaseColor (sRGB, linear A)"),("orm","ORM (Non-Color)"),
        ("normal","Normal (Non-Color)"),("micro_detail_normal","MicroDetail_Normal (Non-Color)")):
        node, = [n for n in nodes if n.bl_idname=="ShaderNodeTexImage" and n.label==label]
        images[key] = node.image
    assert len({image.as_pointer() for image in images.values()}) == 5
    raw_hashes = {}
    if textures is not None:
        for key,image in images.items():
            tex = textures[key]
            raw = raw_pixels(image,tex["channels"])
            assert raw == tex["bytes"], (domain,key,sha(raw),sha(tex["bytes"]))
            assert image.packed_file and image.packed_file.data and image.alpha_mode=="CHANNEL_PACKED"
            assert image.colorspace_settings.interop_id in (
                ("srgb_rec709_scene","srgb_rec709_display") if key=="base_color" else ("data",))
            raw_hashes[key] = sha(raw)
    else:
        for key,image in images.items():
            assert image.packed_file and image.packed_file.data
            raw_hashes[key] = sha(raw_pixels(image,3 if key=="optics_v1" else 4))
    assert raw_hashes == proof["raw_texture_sha256"]
    assert raw_hashes["optics_v1"] == expected["optics_rgb8_sha256"]
    caps = json.loads(mat["reachin_optics_capabilities"])
    assert caps["optics_mode"] == "optics_v1" and caps["normal_convention"] == "open_g_l"
    # The exact reference package has DirectX micro and positive-Y macro.
    assert caps["micro_normal_convention"] == "direct_x_flipped_to_opengl"
    assert caps["normal_mode"] == "layered_macro_micro" and caps["displacement_mode"] == "none"
    return {"raw": raw_hashes, "images": {key: sha(image.packed_file.data) for key,image in images.items()},
            "pointer_ids": sorted(image.as_pointer() for image in images.values()),
            "group_id": group.node_tree.as_pointer()}


def readback(obj, source, cp, textures=None):
    receipt, attrs, domain_faces = source
    names = ("root","pelvis","thigh_l","thigh_twist_01_l","calf_l","calf_twist_01_l","foot_l",
             "ball_l","thigh_r","thigh_twist_01_r","calf_r","calf_twist_01_r","foot_r","ball_r")
    assert tuple(g.name for g in obj.vertex_groups) == names
    mesh = obj.data
    assert len(mesh.vertices) == receipt["render_vertices"] == len(attrs["POSITION"])
    assert len(mesh.polygons) == receipt["triangles"] == 7096
    assert len(mesh.materials) == 3 and not obj.modifiers and obj.parent is None
    proof = json.loads(obj[cp.META])
    assert proof["source"] == receipt and proof["skin_weights_retained"]
    # Source index vertex order and every source file stream survive as exact raw
    # attributes, not merely approximate nearest-point or render equivalence.
    def rows(name,field):
        def value(x):
            v=getattr(x,field)
            try: return tuple(v)
            except TypeError: return v
        return [value(x) for x in mesh.attributes[name].data]
    for name,attr in (("NORMAL","reachin_chart_file_normal"),("TEXCOORD_0","reachin_chart_file_uv")):
        actual=rows(attr,"vector")
        assert actual == attrs[name], (name,actual[:3],attrs[name][:3])
    assert rows("reachin_chart_file_tangent","vector") == [x[:3] for x in attrs["TANGENT"]]
    assert rows("reachin_chart_file_tangent_sign","value") == [x[3] for x in attrs["TANGENT"]]
    for lane in range(4):
        assert rows(f"reachin_chart_joint_{lane}","value") == [x[lane] for x in attrs["JOINTS_0"]]
        assert rows(f"reachin_chart_weight_{lane}","value") == [x[lane] for x in attrs["WEIGHTS_0"]]
    for i,(v,p) in enumerate(zip(mesh.vertices,attrs["POSITION"],strict=True)):
        assert tuple(v.co) == (p[0],-p[2],p[1])
        assert {g.group:g.weight for g in v.groups} == {j:w for j,w in zip(attrs["JOINTS_0"][i],attrs["WEIGHTS_0"][i]) if w>0}
    uv = mesh.uv_layers["UVMap"]
    for loop in mesh.loops:
        u,v=attrs["TEXCOORD_0"][loop.vertex_index]
        assert tuple(uv.uv[loop.index].vector) == (u,struct.unpack("<f",struct.pack("<f",1.-v))[0])
    for i,(expected,faces) in enumerate(zip(receipt["domains"],domain_faces,strict=True)):
        for ordinal, face in zip(expected["face_ordinals"],faces,strict=True):
            poly=mesh.polygons[ordinal]
            assert tuple(poly.vertices)==face and poly.material_index==i
            sides = [stock.owner(obj,mesh.vertices[v]) for v in face]
            assert i == (sides[0] if len(set(sides))==1 else 2)
    graphs = [read_material(mat, expected, textures[i] if textures else None, cp, DOMAINS[i])
              for i,(mat,expected) in enumerate(zip(mesh.materials,receipt["domains"],strict=True))]
    assert len({p for g in graphs for p in g["pointer_ids"]}) == 15
    assert len({g["group_id"] for g in graphs}) == 3
    return graphs


def stock_corner_comparison(native, standard, receipt):
    # The stock glTF importer evaluates an armature at rest and can introduce
    # last-bit position differences. Match every face in retained domain draw
    # order and winding (cyclic rotations only) with no nearest rebind.
    deps=bpy.context.evaluated_depsgraph_get()
    a=native.evaluated_get(deps); b=standard.evaluated_get(deps)
    am=a.to_mesh(); bm=b.to_mesh()
    def corners(obj,mesh,poly):
        uv=mesh.uv_layers.active
        return [(obj.matrix_world@mesh.vertices[mesh.loops[i].vertex_index].co,
                 tuple(uv.uv[i].vector)) for i in poly.loop_indices]
    proof={}
    try:
        for domain,source in zip(DOMAINS,receipt["domains"],strict=True):
            xs=[am.polygons[i] for i in source["face_ordinals"]]
            ys=[p for p in bm.polygons if bm.materials[p.material_index].name==source["material_name"]]
            assert len(xs)==len(ys)==source["triangles"]
            max_p=max_uv=0.
            for x,y in zip(xs,ys,strict=True):
                u,v=corners(a,am,x),corners(b,bm,y)
                dp,du=min(
                    (max((u[i][0]-v[(i+k)%3][0]).length for i in range(3)),
                     max(max(abs(j-l) for j,l in zip(u[i][1],v[(i+k)%3][1])) for i in range(3)))
                    for k in range(3))
                max_p=max(max_p,dp);max_uv=max(max_uv,du)
            # Direct managed source geometry was already proven exact. This
            # is only the separately imported/evaluated stock glTF comparison.
            assert max_p<2e-7 and max_uv==0.,(domain,max_p,max_uv)
            proof[domain]={"triangles":len(xs),"max_position_m":max_p,"max_uv":max_uv}
        return proof
    finally:
        a.to_mesh_clear();b.to_mesh_clear()


def masks(scene,cam,obj,body):
    previous=stock.NAMES
    try:
        stock.NAMES=tuple(m.name for m in obj.data.materials)
        actual=stock.masks(scene,cam,obj,body)
        return {**{name:actual[mat] for name,mat in zip(DOMAINS,stock.NAMES)}, "background":actual["background"]}
    finally:
        stock.NAMES=previous


def import_operator(cp, package):
    before=set(bpy.context.scene.objects)
    result=bpy.ops.reachin.import_charted_pair(filepath=str(package/"chart_delivery.json"))
    assert result=={"FINISHED"},result
    new,=set(bpy.context.scene.objects)-before
    assert new.get(cp.META) and bpy.context.active_object==new
    return new


def reject(path, label):
    before=inventory()
    selected=tuple(sorted(o.as_pointer() for o in bpy.context.selected_objects))
    active=bpy.context.active_object
    try:
        result=bpy.ops.reachin.import_charted_pair(filepath=str(path))
        assert result=={"CANCELLED"},(label,result)
    except RuntimeError as exc:
        assert "Verified charted-pair import failed" in str(exc), (label,str(exc))
    assert inventory()==before and bpy.context.active_object==active
    assert tuple(sorted(o.as_pointer() for o in bpy.context.selected_objects))==selected
    print("MANAGED_CHART_REJECT",label,flush=True)


def bad_packages(work, base):
    for label in ("receipt-edit","glb-edit-rehashed","swapped-recipe","swapped-domain","missing-glb","symlink-glb"):
        bad=work/label
        shutil.copytree(base,bad)
        rpath=bad/"chart_delivery.json"
        data=json.loads(rpath.read_text())
        glb=bad/"stocking_lod0.glb"
        recipe=bad/"recipe.rsk.json"
        if label=="receipt-edit":
            data["raw_vertices"]+=1
            rpath.write_text(json.dumps(data,indent=2))
        elif label=="glb-edit-rehashed":
            raw=bytearray(glb.read_bytes())
            raw[-16]^=1
            glb.write_bytes(raw)
            data["glb_sha256"]=sha(raw)
            rpath.write_text(json.dumps(data,indent=2))
        elif label=="swapped-recipe":
            raw=recipe.read_bytes()+b" "
            recipe.write_bytes(raw)
            data["resolved_recipe_sha256"]=sha(raw)
            rpath.write_text(json.dumps(data,indent=2))
        elif label=="swapped-domain":
            data["domains"][0],data["domains"][1]=data["domains"][1],data["domains"][0]
            rpath.write_text(json.dumps(data,indent=2))
        elif label=="missing-glb":
            glb.unlink()
        elif label=="symlink-glb":
            glb.unlink(); glb.symlink_to(base/"stocking_lod0.glb")
        reject(rpath,label)


def compare(a,b,regions):
    return {name: visual.statistics([abs(visual.luma(a,i)-visual.luma(b,i)) for i in ids])
            for name,ids in regions.items()}


def visible(obj, show):
    obj.hide_render=not show


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--cli",type=Path,required=True)
    p.add_argument("--lib",type=Path,required=True)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--old-cli",type=Path)
    p.add_argument("--old-lib",type=Path)
    p.add_argument("--save-preview",action="store_true")
    args=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    args.work=args.work.resolve(); args.work.mkdir()
    assert bpy.app.version==(5,3,0)
    cli=args.cli.resolve(); libpath=args.lib.resolve(); work=args.work
    bpy.ops.wm.read_factory_settings(use_empty=True)
    abi,cp,lib=install(work,libpath)
    global stock, visual
    import check_blender53_charted_pair as stock
    import check_blender53_managed_visual as visual
    assert Path(cp.__file__).resolve().is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    dirs=stock.prepare(cli,args.old_cli.resolve() if args.old_cli else None,work)
    if args.old_cli:
        old_pair=work/"old-exact-chart"
        stock.invoke(args.old_cli.resolve(),"export-charted-pair","--recipe",
                     work/"mist-generic-neutral.rsk.json","--out",old_pair)
        assert {p.name:sha(p.read_bytes()) for p in old_pair.iterdir()} == {
            p.name:sha(p.read_bytes()) for p in dirs["base"].iterdir()}
    scene=bpy.context.scene; scene.render.engine="CYCLES"
    # Existing user material/object remain editable and unchanged, not targets.
    artist_mesh=bpy.data.meshes.new("Artist unrelated mesh")
    artist=bpy.data.objects.new("Artist untouched",artist_mesh)
    scene.collection.objects.link(artist)
    artist_mat=bpy.data.materials.new("Artist edited")
    artist.data.materials.append(artist_mat)
    artist_mat.node_tree.nodes.get("Principled BSDF").inputs["Roughness"].default_value=.731
    artist.select_set(True); bpy.context.view_layer.objects.active=artist
    artist_state=(artist.as_pointer(),artist.data.as_pointer(),artist_mat.as_pointer(),
                  artist_mat.node_tree.nodes.get("Principled BSDF").inputs["Roughness"].default_value)
    bad_packages(work,dirs["base"])
    if args.old_lib:
        # ABI 1.x old library lacks only the new optional symbol. The actual
        # operator must not alias the generic native route as a fallback.
        previous=os.environ.get("REACHIN_FFI_LIB")
        os.environ["REACHIN_FFI_LIB"]=str(args.old_lib.resolve())
        try: reject(dirs["base"]/"chart_delivery.json","old-abi-no-verifier")
        finally:
            if previous is None: os.environ.pop("REACHIN_FFI_LIB")
            else: os.environ["REACHIN_FFI_LIB"]=previous
    # Late graph construction failure after two generated domain materials
    # and their graphs/images are created must leave no new datablocks.
    original=cp._new_domain_material
    def late(obj,chart,macro,staged):
        m=original(obj,chart,macro,staged)
        if chart["domain"]=="right": raise RuntimeError("injected late right material failure")
        return m
    with patch.object(cp,"_new_domain_material",late):
        reject(dirs["base"]/"chart_delivery.json","late-material-transaction")
    objs,states,sources={}, {}, {}
    for name in ("base","left","right"):
        d=dirs[name]
        receipt=json.loads((d/"chart_delivery.json").read_text())
        doc,attrs,faces=glb_streams(d/"stocking_lod0.glb")
        source=(receipt,attrs,faces);sources[name]=source
        # Independent raw ABI view read from exact same retained input;
        # compare every packed host pixel after actual operator import.
        raw=cp._texture_handle(lib,cp._read_package(str(d/"chart_delivery.json")))
        encoded_png_readback(d/"stocking_lod0.glb",doc,raw)
        obj=import_operator(cp,d);objs[name]=obj
        states[name]=readback(obj,source,cp,raw)
        visible(obj,False)
    assert artist_state==(artist.as_pointer(),artist.data.as_pointer(),artist_mat.as_pointer(),
                          artist_mat.node_tree.nodes.get("Principled BSDF").inputs["Roughness"].default_value)
    assert len({p for state in states.values() for g in state for p in g["pointer_ids"]})==45
    assert len({g["group_id"] for state in states.values() for g in state})==9
    for name,selected in (("left",0),("right",1)):
        for i,(before,after) in enumerate(zip(states["base"],states[name],strict=True)):
            for key,value in before["raw"].items():
                assert (value!=after["raw"][key]) == (i==selected and key=="orm"),(name,i,key)
    assert sources["base"][1:]==sources["left"][1:]==sources["right"][1:]
    # Fixed actual neutral lookdev scene: same Generic body, camera/lighting
    # and geometry for all lanes; no manual production node changes.
    body=visual.read_bundled_body()
    scene,cam,_=visual.setup_scene()
    visible(objs["base"],True)
    regions=masks(scene,cam,objs["base"],body)
    corner=stock.world_corner_digest(objs["base"])
    assert corner[1]==7096
    pixels={}
    for name in ("base","left","right"):
        for n,obj in objs.items():visible(obj,n==name)
        assert stock.world_corner_digest(objs[name])==corner
        out=work/f"managed-{name}.exr"
        pixels[name]=visual.render(scene,out)
        if args.save_preview:stock.preview(out,scene,work/f"managed-{name}.png")
    # Diagnostic-only generated material copies. Leave production assets
    # intact; swap opaque-free baked Alpha instead of Optics V1 for A/B.
    for n,obj in objs.items():visible(obj,n=="base")
    baseline_materials=list(objs["base"].data.materials)
    ablations=[]
    try:
        for i,mat in enumerate(baseline_materials):
            copy=mat.copy()
            ablations.append(copy)
            bsdf,=[n for n in copy.node_tree.nodes if n.bl_idname=="ShaderNodeBsdfPrincipled"]
            group=bsdf.inputs["Alpha"].links[0].from_node
            baked=group.inputs["Baked Alpha"].links[0].from_socket
            copy.node_tree.links.remove(bsdf.inputs["Alpha"].links[0])
            copy.node_tree.links.new(baked,bsdf.inputs["Alpha"])
            objs["base"].data.materials[i]=copy
        out=work/"managed-static-alpha-ablation.exr"
        pixels["static_alpha_ablation"]=visual.render(scene,out)
        if args.save_preview:stock.preview(out,scene,work/"managed-static-alpha-ablation.png")
    finally:
        for i,mat in enumerate(baseline_materials):objs["base"].data.materials[i]=mat
        for copy in ablations:bpy.data.materials.remove(copy)
    # Real standard glTF importer fallback, same physical corner geometry,
    # no native graph edits. It can duplicate vertex instances.
    for obj in objs.values():visible(obj,False)
    before=set(scene.objects)
    assert bpy.ops.import_scene.gltf(filepath=str(dirs["base"]/"stocking_lod0.glb"))=={"FINISHED"}
    added=set(scene.objects)-before
    stock_obj,=[o for o in added if o.type=="MESH" and len(o.data.polygons)==7096
                and len(o.data.materials)==3]
    for o in added:
        if o.type=="MESH" and o!=stock_obj:o.hide_render=True
    stock_corner_proof=stock_corner_comparison(objs["base"],stock_obj,sources["base"][0])
    stock_counts=stock.check_partition(stock_obj,sources["base"][0])[1]
    stock_vertex_count=len(stock_obj.data.vertices)
    out=work/"stock-gltf.exr";pixels["stock"]=visual.render(scene,out)
    if args.save_preview:stock.preview(out,scene,work/"stock-gltf.png")
    for obj in added:obj.hide_render=True
    # Save direct left lane only as visible, detach original package names and
    # reopen actual packed file. Entire other scenes/materials stay intact.
    for n,obj in objs.items():visible(obj,n=="left")
    left_name=objs["left"].name
    blend=work/"managed-left-packed.blend"
    assert bpy.ops.wm.save_as_mainfile(filepath=str(blend))=={"FINISHED"}
    for n in ("base","left","right"):
        dirs[n].rename(work/f"detached-{n}")
        assert not dirs[n].exists()
    assert bpy.ops.wm.open_mainfile(filepath=str(blend))=={"FINISHED"}
    left=bpy.context.scene.objects[left_name]
    restored=readback(left,sources["left"],cp)
    before=states["left"]
    for old,new in zip(before,restored,strict=True):
        assert old["raw"]==new["raw"] and old["images"]==new["images"]
    assert stock.world_corner_digest(left)==corner
    scene=bpy.context.scene
    reopened=visual.render(scene,work/"managed-left-reopen.exr")
    assert max(abs(a-b) for a,b in zip(reopened,pixels["left"],strict=True))==0.
    summary={name:compare(pixels["base"],pixels[name],regions)
             for name in ("left","right","stock","static_alpha_ablation")}
    for name,other in (("left","right"),("right","left")):
        data=summary[name]
        assert data[name]["mean"]>.001 and data[name]["mean"]>2*data[other]["mean"],(name,data)
    assert all(s["background"]["max"]==0. for s in summary.values()),summary
    assert sum(summary["static_alpha_ablation"][d]["mean"] for d in DOMAINS)>.003
    assert sum(summary["stock"][d]["mean"] for d in DOMAINS)>.003
    result={"scope":"actual installed static managed material-local OpticsV1, no posed/physical/inverse claim",
            "geometry_sha256":corner[0],"source_render_vertices":len(sources["base"][1]["POSITION"]),
            "triangles":corner[1],"stock_host_vertices":stock_vertex_count,
            "stock_evaluated_corner_comparison":stock_corner_proof,
            "domain_faces":{name:source["triangles"] for name,source in zip(DOMAINS,sources["base"][0]["domains"])},
            "stock_material_faces":stock_counts,"ray_mask_pixels":{k:len(v) for k,v in regions.items()},
            "intervention_abs_linear_luma_delta":summary,
            "raw_image_proof":{n:[g["raw"] for g in states[n]] for n in states},
            "packed_reopen_max_rgba_delta":0,"fixed_scene_qa_ablation_not_production":True}
    (work/"managed_charted_pair_receipt.json").write_text(json.dumps(result,indent=2))
    print("BLENDER53_MANAGED_CHARTED_PAIR_PASS "+json.dumps(result,sort_keys=True),flush=True)


if __name__=="__main__":
    main()
