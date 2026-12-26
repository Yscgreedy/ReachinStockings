"""Opt-in standard glTF import of verified v1 selected-leg LOD0 chart package.

Run in Blender 5.3; no Reachin DLL, legacy importer, renderer or node rewrites.
Scene data ownership is a new collection per import. Exact source JSON lives
in a packed Blender Text; chart corner attributes never replace render UV.
"""
from __future__ import annotations

import argparse
import base64
import json
import math
import os
from pathlib import Path
import sys
import tempfile
import uuid

import bpy

if __package__:
    # In the installed ZIP, both canonical modules are siblings. Never add
    # the addon directory or checkout to Blender's global module search path.
    from .reachin_single_leg_package import (BONES, PARENTS, ID_ATTR, SCHEMA, inspect_package,
        oriented_key, require, sha, verified_clone)
else:
    # Blender --python does not always add the script's directory. Retain the
    # standalone entry point, restoring its temporary search-path change.
    _tool_dir=str(Path(__file__).resolve().parent)
    sys.path.insert(0,_tool_dir)
    try:
        from reachin_single_leg_package import (BONES, PARENTS, ID_ATTR, SCHEMA, inspect_package,
            oriented_key, require, sha, verified_clone)
    finally:
        sys.path.remove(_tool_dir)

OWNER="reachin_single_leg_owner"
META="reachin_single_leg_text"
PROPERTIES=(OWNER,META,"reachin_single_leg_side","reachin_single_leg_piece","reachin_single_leg_package_sha256")
ATTRS={
    "reachin_output_triangle":("INT","value"),
    "reachin_output_corner":("INT","value"),
    "reachin_chart_valid":("BOOLEAN","value"),
    "reachin_chart_uv":("FLOAT_VECTOR","vector"),
    "reachin_chart_source_face":("INT","value"),
    "reachin_chart_source_corner":("INT","value"),
    "reachin_chart_source_barycentric":("FLOAT_VECTOR","vector"),
}
DATA_TYPES=("objects","collections","meshes","armatures","materials","images",
            "node_groups","actions","texts","cameras","lights","curves","shape_keys")


def snapshots():
    return {kind:{x.as_pointer() for x in getattr(bpy.data,kind)} for kind in DATA_TYPES}


def new_data(before,kind):
    return [x for x in getattr(bpy.data,kind) if x.as_pointer() not in before[kind]]


def rollback(before):
    # Remove only datablocks created by our operation, in ownership order.
    # No unlink/deletion or material editing of pre-existing datablocks.
    for kind in DATA_TYPES:
        group=getattr(bpy.data,kind)
        for data in new_data(before,kind):
            group.remove(data,do_unlink=True)


def active_uv_name(mesh):
    layer=mesh.uv_layers.active
    require(len(mesh.uv_layers)==1 and layer is not None and layer.active_render,
            "standard render UV not active")
    return layer.name


def check_skin_rest(arm,package):
    require(len(arm.data.bones)==14 and set(arm.data.bones.keys())==set(BONES),"imported skin bone inventory changed")
    world=[]
    for i,name in enumerate(BONES):
        node=package.doc["nodes"][i]
        parent=PARENTS[i]
        bone=arm.data.bones[name]
        require((bone.parent.name if bone.parent else None)==(BONES[parent] if parent is not None else None),
                "imported skin parent hierarchy changed")
        local=tuple(node["translation"])
        x,y,z=local if parent is None else tuple(a+b for a,b in zip(local,world[parent]))
        world.append((x,y,z))
        actual=arm.matrix_world@bone.head_local
        require(all(math.isfinite(a) and abs(a-b)<=4e-6 for a,b in zip(actual,(x,-z,y))),
                "imported neutral bone head changed")
    # Rest head and hierarchy only, not a claim about tail orientation,
    # animation/pose or the body solver.


def upstream_packed_images(socket):
    # Follow actual native links until image leaves, without interpreting a
    # private Reachin node graph. Material is the standard importer output.
    digests=set()
    seen=set()
    def visit(sock):
        key=sock.as_pointer()
        if key in seen:return
        seen.add(key)
        for link in sock.links:
            node=link.from_node
            if node.type=="TEX_IMAGE":
                require(node.image is not None and node.image.packed_file is not None,
                        "linked standard image is missing or unpacked")
                digests.add(sha(node.image.packed_file.data))
            else:
                for inp in node.inputs:
                    if inp.is_linked:visit(inp)
    visit(socket)
    return digests


def check_standard_roles(material,package):
    require(material is not None and material.use_nodes,"missing standard material")
    graph=material.node_tree
    bsdfs=[n for n in graph.nodes if n.type=="BSDF_PRINCIPLED"]
    require(len(bsdfs)==1,"missing standard Principled material")
    base,normal,orm=package.png_hashes
    for role,want in (("Base Color",base),("Alpha",base),("Roughness",orm),("Normal",normal)):
        sock=bsdfs[0].inputs[role]
        require(sock.is_linked and upstream_packed_images(sock)=={want},f"standard {role} image role mismatch")
    metallic=bsdfs[0].inputs["Metallic"]
    if metallic.is_linked:
        require(upstream_packed_images(metallic)=={orm},"standard Metallic image role mismatch")


def validate_mesh(mesh_obj,arm,package,owner_before):
    mesh=mesh_obj.data
    require(mesh_obj.data.as_pointer() not in owner_before["meshes"]
            and arm.data.as_pointer() not in owner_before["armatures"],"existing mesh/armature reused")
    require(mesh.shape_keys is None and len(mesh.polygons)==len(package.triangles),"imported face inventory changed")
    bpy.context.view_layer.update()
    check_skin_rest(arm,package)
    mods=[m for m in mesh_obj.modifiers if m.type=="ARMATURE"]
    require(len(mods)==1 and mods[0].object==arm,"imported mesh is not bound to its armature")
    attr=mesh.attributes.get(ID_ATTR)
    require(attr is not None and attr.domain=="POINT" and attr.data_type=="FLOAT"
            and len(attr.data)==len(mesh.vertices),"missing/incorrect exact POINT vertex identity")
    prepared=[]
    expected_used={i for tri in package.triangles for i in tri}
    for item in attr.data:
        f=float(item.value)
        require(math.isfinite(f) and f.is_integer() and 0<=f<len(package.positions),"invalid imported vertex ID")
        prepared.append(int(f))
    require(len(prepared)==len(set(prepared)) and set(prepared)==expected_used,
            "missing, duplicate or foreign prepared vertex identity")
    bpy.context.view_layer.update()
    for v in mesh.vertices:
        original=prepared[v.index]
        x,y,z=package.positions[original]
        actual=mesh_obj.matrix_world@v.co
        require(all(math.isfinite(a) and abs(a-b)<=4e-6 for a,b in zip(actual,(x,-z,y))),
                "imported neutral geometry mismatch")
        expected=package.skin_weights[original]
        got={mesh_obj.vertex_groups[g.group].name:float(g.weight) for g in v.groups if g.weight>0.0}
        require(set(got)==set(expected) and all(abs(got[k]-expected[k])<=2e-6 for k in expected)
                and abs(sum(got.values())-1)<1e-4,"imported side skin weights mismatch")
    name=active_uv_name(mesh)
    uv=mesh.uv_layers[name]
    # Caller supplied exact emitted orientation; Blender can reorder polygons
    # and cyclically rotate loops, but may not reverse or ambiguously duplicate.
    row_by_loop={}
    seen=set()
    for p in mesh.polygons:
        loops=list(p.loop_indices)
        ids=tuple(prepared[mesh.loops[l].vertex_index] for l in loops)
        key=oriented_key(ids)
        require(key in package.oriented,"missing/reversed imported source triangle")
        output=package.oriented[key]
        require(output not in seen and p.material_index==0,"duplicate imported triangle/material mismatch")
        seen.add(output)
        source=package.triangles[output]
        mapped=package.mapped.get(output)
        for l,id_ in zip(loops,ids):
            original_corner=source.index(id_)
            gu,gv=package.uv[id_]
            u,v=uv.uv[l].vector
            require(math.isfinite(u) and math.isfinite(v) and abs(u-gu)<=2e-6
                    and abs(v-(1.0-gv))<=2e-6,"standard render UV changed")
            row_by_loop[l]=(output,original_corner,mapped["corners"][original_corner] if mapped else None,
                            mapped["source_triangle"] if mapped else -1)
    require(len(seen)==len(package.triangles) and len(row_by_loop)==len(mesh.loops),
            "missing prepared loop correspondence")
    # Standard importer material is kept as-is. Private micro/optics are not
    # claimed as imported shading inputs.
    require(len(mesh.materials)==1 and mesh.materials[0] is not None,"missing standard glTF material")
    material=mesh.materials[0]
    require(material.as_pointer() not in owner_before["materials"] and material.use_nodes,
            "existing or non-node material reused")
    graph=material.node_tree
    check_standard_roles(material,package)
    images=[n.image for n in graph.nodes if n.type=="TEX_IMAGE" and n.image is not None]
    require(len(images)>=3 and all(im.as_pointer() not in owner_before["images"]
            and im.packed_file is not None for im in images),"standard images not newly packed")
    image_hashes={sha(im.packed_file.data) for im in images}
    require(set(package.png_hashes)<=image_hashes,"packed standard image bytes changed or missing")
    return row_by_loop


def attach_chart(mesh,row_by_loop,package):
    uv_name=active_uv_name(mesh)
    before_uv=tuple(tuple(v.vector) for v in mesh.uv_layers[uv_name].uv)
    attrs={}
    for name,(dtype,_) in ATTRS.items():
        require(mesh.attributes.get(name) is None,"reserved handoff attribute collision")
        mesh.attributes.new(name=name,type=dtype,domain="CORNER")
    attrs={name:mesh.attributes[name] for name in ATTRS}
    # Vector attribute (not a UV layer) avoids implicit activation by Blender.
    for loop in range(len(mesh.loops)):
        oi,ci,corner,face=row_by_loop[loop]
        attrs["reachin_output_triangle"].data[loop].value=oi
        attrs["reachin_output_corner"].data[loop].value=ci
        attrs["reachin_chart_valid"].data[loop].value=corner is not None
        attrs["reachin_chart_source_face"].data[loop].value=face
        attrs["reachin_chart_source_corner"].data[loop].value=-1
        if corner is None:
            attrs["reachin_chart_uv"].data[loop].vector=(0.0,0.0,0.0)
            attrs["reachin_chart_source_barycentric"].data[loop].vector=(0.0,0.0,0.0)
        else:
            u,v=corner["sample"]["canonical_uv"]
            bary=corner["barycentric"]
            attrs["reachin_chart_uv"].data[loop].vector=(u,v,0.0)
            attrs["reachin_chart_source_barycentric"].data[loop].vector=bary
            if bary.count(1.0)==1 and bary.count(0.0)==2:
                attrs["reachin_chart_source_corner"].data[loop].value=bary.index(1.0)
    mesh.update()
    require(active_uv_name(mesh)==uv_name
            and tuple(tuple(v.vector) for v in mesh.uv_layers[uv_name].uv)==before_uv,
            "chart metadata changed active render UV")
    # All exact f64 samples and original byte spellings are preserved in Text;
    # Blender CORNER float vectors are explicitly a display approximation.
    return uv_name


def metadata(collection,mesh,arm,package):
    owner=uuid.uuid4().hex
    text=bpy.data.texts.new("Reachin Single Leg Receipt "+owner)
    text.use_fake_user=True
    receipt={"schema":SCHEMA,"owner":owner,"identity":package.identity,
             "lod0_package_sha256":package.package_sha256,"file_sha256":package.file_hashes,
             "chart_map_base64":base64.b64encode(package.raw["chart_map.json"]).decode("ascii"),
             "chart_samples_base64":base64.b64encode(package.raw["chart_samples.json"]).decode("ascii"),
             "mapping_status":"sparse_mapped","shading":"standard_gltf_fallback_only",
             "exact_samples":"output_triangle/output_corner lookup in archived chart_samples",
             "render_uv":active_uv_name(mesh.data)}
    text.write(json.dumps(receipt,separators=(",",":"),ensure_ascii=True,allow_nan=False))
    for datablock in [collection,mesh,arm]:
        require(all(k not in datablock for k in PROPERTIES),"reserved owner metadata collision")
        for key,val in zip(PROPERTIES,(owner,text.name,package.identity["side"],
                  package.identity["piece_id"],package.package_sha256)):
            datablock[key]=val
    return receipt


def output_check(out):
    if out is None:
        return None
    path=Path(out)
    require(path.suffix.lower()==".blend" and path.parent.is_dir()
            and not path.exists() and not path.is_symlink(),"output must be a new .blend file")
    return path


def save_new(path):
    # Save a private temporary copy in the requested destination directory,
    # then atomically install without replacing any existing path. No save
    # of the currently opened file. Link failure is a hard failure.
    with tempfile.TemporaryDirectory(prefix=".reachin-single-leg-save-",dir=path.parent) as temp:
        f=Path(temp)/"scene.blend"
        require(bpy.ops.wm.save_as_mainfile(filepath=str(f),copy=True)=={"FINISHED"},"Blender save failed")
        os.link(f,path)


def import_package(path, *, expected_sha256=None, out=None):
    """Preflight before scene mutation, import one new owned collection."""
    require(bpy.app.version[:2]==(5,3),"this handoff is defined for Blender 5.3")
    require(bpy.context.mode=="OBJECT","start in Object mode")
    out=output_check(out)
    package=inspect_package(path,expected_sha256)
    # Snapshot after all input validation. Only trusted byte snapshots enter
    # Blender's importer; source file paths/bytes never do.
    clone=verified_clone(package)
    before=snapshots()
    view=bpy.context.view_layer
    scene=bpy.context.scene
    prior_active=view.objects.active
    prior_selected=[obj for obj in view.objects if obj.select_get()]
    prior_layer=view.active_layer_collection
    def restore_context():
        if bpy.context.scene==scene and bpy.context.view_layer==view:
            view.active_layer_collection=prior_layer
            wanted={o.as_pointer() for o in prior_selected}
            for o in view.objects:
                select=o.as_pointer() in wanted
                if o.select_get()!=select:
                    o.select_set(select)
            view.objects.active=prior_active
    try:
        with tempfile.TemporaryDirectory(prefix="reachin-single-leg-") as temp:
            f=Path(temp)/"verified.glb"
            f.write_bytes(clone)
            result=bpy.ops.import_scene.gltf(filepath=str(f),merge_vertices=False,
                import_pack_images=True,disable_bone_shape=True,
                import_scene_as_collection=False,import_scene_extras=False)
            require(result=={"FINISHED"},"standard Blender glTF import failed")
        objects=new_data(before,"objects")
        require(len(objects)==2 and sorted(o.type for o in objects)==["ARMATURE","MESH"],
                f"imported object inventory mismatch: {[(o.name,o.type) for o in objects]}")
        mesh=next(o for o in objects if o.type=="MESH")
        arm=next(o for o in objects if o.type=="ARMATURE")
        require(bpy.context.scene==scene and bpy.context.view_layer==view,"unexpected scene context change")
        rows=validate_mesh(mesh,arm,package,before)
        attach_chart(mesh.data,rows,package)
        collection=bpy.data.collections.new("Reachin Single Leg "+package.identity["side"])
        scene.collection.children.link(collection)
        for o in objects:
            collection.objects.link(o)
            for c in list(o.users_collection):
                if c!=collection:
                    c.objects.unlink(o)
        # Importer should not need another collection for this scene, but
        # remove any new empty transient collections without touching others.
        for c in new_data(before,"collections"):
            if c!=collection:
                require(len(c.objects)==0 and len(c.children)==0,"unexpected temporary collection content")
                bpy.data.collections.remove(c,do_unlink=True)
        receipt=metadata(collection,mesh,arm,package)
        restore_context()
        if out is not None:
            save_new(out)
        return collection,receipt
    except Exception:
        rollback(before)
        raise
    finally:
        # Keep caller selection/active layer stable on success and failure.
        restore_context()


def main(argv=None):
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package",required=True)
    parser.add_argument("--expected-sha256")
    parser.add_argument("--out")
    args=parser.parse_args(argv)
    collection,receipt=import_package(args.package,expected_sha256=args.expected_sha256,out=args.out)
    print("REACHIN_SINGLE_LEG_IMPORT "+json.dumps({
        "collection":collection.name,"identity":receipt["identity"],
        "lod0_package_sha256":receipt["lod0_package_sha256"],"shading":receipt["shading"],
    },sort_keys=True))


if __name__=="__main__":
    main(sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else [])
