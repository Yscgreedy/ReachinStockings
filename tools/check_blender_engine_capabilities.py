"""Actual Blender 5.3 graph/UV/legacy state checks, no FFI or rendered BRDF claim.

Uses synthetic ABI-shaped data and a minimal glTF transmission control. The
installed native-ABI and full exported GLB suites remain separate required gates.
"""
from __future__ import annotations

from array import array
import json
from pathlib import Path
import runpy
import struct
import sys
import tempfile
import types
import zlib

import bpy
from mathutils import Matrix

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "plugins" / "blender"))
import reachin_stockings  # noqa: E402
from reachin_stockings.engine_capabilities import (  # noqa: E402
    CYCLES, EEVEE, PRINCIPLED_INPUTS, engine_capability_receipt, require_principled_contract,
)
from reachin_stockings.geometry import build_native_mesh  # noqa: E402
from reachin_stockings.materials import on_stocking_generated  # noqa: E402

VALUES = {"base_diffuse_roughness": 0.42, "specular_roughness_anisotropy": 0.67,
          "specular_weight": 0.8, "specular_roughness": 0.39, "geometry_thin_walled": True,
          "geometry_opacity": 0.4, "coat_weight": 0.0, "fuzz_weight": 0.0}


def material_graph(name, engine, *, tangents=True, textures=None):
    scene = bpy.context.scene
    scene.render.engine = engine
    mesh = bpy.data.meshes.new(name+"-mesh")
    mesh.from_pydata([(0,0,0),(1,0,0),(0,1,0)],[],[(0,1,2)])
    uv = mesh.uv_layers.new(name="UVMap")
    uv.uv.foreach_set("vector", [0,0,1,0,0,1])
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    _, caps = on_stocking_generated(obj, VALUES, {}, textures, has_tangents=tangents)
    mat = obj.data.materials[0]
    bsdf, = [node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED"]
    output, = [node for node in mat.node_tree.nodes if node.type == "OUTPUT_MATERIAL"]
    receipt = caps["engine_capabilities"]
    assert json.loads(mat["reachin_optics_capabilities"])["engine_capabilities"] == receipt
    assert scene.render.engine == engine == receipt["active_engine_at_build"]
    assert receipt["assessment"] == "source_conditioned_not_render_measurement", receipt["assessment"]
    assert receipt["build_hash"] == "02f0899d78e3"
    assert set(receipt["inputs"]) == set(PRINCIPLED_INPUTS)
    for name, state in receipt["material_options_readback"].items():
        assert state == getattr(mat, name, None)
    return obj, mat, bsdf, output, receipt


def state(receipt, socket, engine):
    return receipt["inputs"][socket]["effective"][engine]["state"]


def graph_checks():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    reachin_stockings.register()
    # The missing-socket control is synthetic, not an emulated renderer.
    try:
        require_principled_contract(types.SimpleNamespace(inputs=set(PRINCIPLED_INPUTS)-{"Diffuse Roughness"}))
        raise AssertionError("missing known socket was silently accepted")
    except RuntimeError as exc:
        assert "Diffuse Roughness" in str(exc)
    obj, mat, bsdf, output, cycles = material_graph("capability-cycles", CYCLES)
    _, _, _, _, eevee = material_graph("capability-eevee", EEVEE)
    assert cycles["inputs"] == eevee["inputs"], "Selecting the renderer altered the produced graph"
    inputs = cycles["inputs"]
    assert inputs["Diffuse Roughness"]["requested"]["value"] == 0.42
    assert abs(inputs["Diffuse Roughness"]["mapped"]["stored_default"] - 0.42) < 1e-6
    assert abs(inputs["Specular IOR Level"]["mapped"]["stored_default"] - 0.4) < 1e-6
    for name in ("Diffuse Roughness", "Anisotropic", "Anisotropic Rotation", "Tangent"):
        assert state(cycles,name,EEVEE) == "ignored_by_engine", name
        assert state(cycles,name,CYCLES) == "source_consumed_conditionally", name
    assert inputs["Tangent"]["mapped"]["upstream"][0]["node_type"] == "ShaderNodeTangent"
    assert cycles["distribution"] == "MULTI_GGX", cycles["distribution"]
    for engine in (CYCLES, EEVEE):
        assert state(cycles,"Thin Wall",engine) == "inactive_for_current_graph"
        assert state(cycles,"Transmission Weight",engine) == "inactive_zero_weight"
        assert state(cycles,"Subsurface Weight",engine) == "inactive_zero_weight"
        assert state(cycles,"Coat Roughness",engine) == "inactive_zero_coat_weight"
        assert state(cycles,"Sheen Roughness",engine) == "inactive_zero_sheen_weight"
    assert inputs["Alpha"]["mapped"]["mode"] == "constant"
    assert abs(inputs["Alpha"]["mapped"]["stored_default"] - 0.4) < 1e-6
    _, _, _, _, no_tangent = material_graph("capability-no-tangent", EEVEE, tangents=False)
    assert no_tangent["inputs"]["Anisotropic"]["requested"]["value"] == 0.67
    assert no_tangent["inputs"]["Anisotropic"]["mapped"]["stored_default"] == 0
    for name in ("Anisotropic","Anisotropic Rotation","Tangent"):
        assert state(no_tangent,name,CYCLES) == "inactive_zero_anisotropy"
        assert state(no_tangent,name,EEVEE) == "ignored_by_engine"
    orm={"width":2,"height":2,"channels":3,"color_space":0,"bytes":bytes((255,64,0))*4}
    _, _, _, _, mapped = material_graph("capability-orm", CYCLES, textures={"orm":orm})
    assert mapped["inputs"]["Roughness"]["requested"]["value"] == 0.39
    assert mapped["inputs"]["Roughness"]["mapped"]["mode"] == "linked"
    assert mapped["inputs"]["Roughness"]["mapped"]["upstream"][0]["socket"] == "Green"
    # Read back deliberate test edits: the stored production snapshot is not a live monitor.
    def reread(build="02f0899d78e3"):
        return engine_capability_receipt(mat,bsdf,output,VALUES,has_tangents=True,
            tangent_mode="uv_tangent_anisotropic",normal_mode="mesh_normals_only",
            optics_mode="scalar_opacity_fallback",host_version=tuple(bpy.app.version),
            build_hash=build,active_engine=bpy.context.scene.render.engine)
    bsdf.distribution="GGX"
    modified=reread()
    assert state(modified,"Thin Wall",CYCLES)=="inactive_for_current_graph"
    assert "Alpha visibility is used instead of native transmission" in modified["inputs"]["Thin Wall"]["effective"][CYCLES]["reason"]
    assert "Optics V1" not in modified["inputs"]["Thin Wall"]["effective"][CYCLES]["reason"]
    assert state(modified,"Thin Wall",EEVEE)=="source_consumed_conditionally"
    bsdf.inputs["Subsurface Weight"].default_value=0.2
    modified=reread()
    assert all(state(modified,"Thin Wall",engine)=="source_consumed_conditionally" for engine in (CYCLES,EEVEE))
    unknown=reread("custom-build")
    assert unknown["assessment"]=="unverified_host_build"
    assert all(v["state"]=="unverified_host_build" for x in unknown["inputs"].values() for v in x["effective"].values())
    bsdf.distribution="MULTI_GGX"
    bsdf.inputs["Subsurface Weight"].default_value=0.0
    assert json.loads(mat["reachin_optics_capabilities"])["engine_capabilities"]==cycles
    print("BLENDER_ENGINE_CAPABILITIES_PASS "+json.dumps({"engines":[CYCLES,EEVEE],"engine_rendered":False,
        "known_inputs":len(inputs),"eevee_ignored":4,"source_assessment":cycles["assessment"],
        "zero_lobes":True,"no_tangent":True,"linked_orm":True,"unknown_build":True,
        "material_options":cycles["material_options_readback"],"thickness":cycles["output_thickness_readback"]}))
    return obj, cycles


def uv_tangent_record(mesh):
    uv = array("f", [0.0]) * (2*len(mesh.loops))
    mesh.uv_layers["UVMap"].uv.foreach_get("vector",uv)
    mesh.calc_tangents(uvmap="UVMap")
    tangent = [component for loop in mesh.loops for component in (*loop.tangent, loop.bitangent_sign)]
    data=struct.pack("<"+"f"*(len(uv)+len(tangent)),*uv,*tangent)
    return list(uv), tangent, f"{zlib.crc32(data)&0xffffffff:08x}"


def geometry_checks(graph_receipt):
    lod={"positions":[(0,0,0),(1,0,0),(0,1,0),(1,0,0),(1,1,0),(0,1,0)],
         "normals":[(0,0,1)]*6,"indices":[0,1,2,3,4,5],
         "uvs":[(0,0),(1,0),(0,1),(0,0),(0,1),(1,1)],
         "stretches":[1.0]*6,"s_params":[0.0]*6,"has_tangents":True,
         "tangents":[(1,0,0,1)]*3+[(-1,0,0,-1)]*3}
    crc={}
    for name,transform in (("normal",Matrix.Identity(4)),("reflected",Matrix.Diagonal((-1.0,1.0,1.0,1.0)))):
        mesh=build_native_mesh("uv-"+name,lod,transform)
        expected=[value for loop in mesh.loops for value in lod["uvs"][loop.vertex_index]]
        actual=uv_tangent_record(mesh)
        assert actual[0]==expected
        # Deliberate deprecated reference in a test only: old loop API gives
        # identical float32 UV/tangent values and order on the same 5.3 host.
        old=mesh.copy()
        old.uv_layers["UVMap"].data.foreach_set("uv",expected)
        assert uv_tangent_record(old)==actual
        assert set(actual[1][3::4])=={-1.0,1.0},actual[1]
        crc[name]=actual[2]
        bpy.data.meshes.remove(old)
        obj=bpy.data.objects.new("uv-"+name,mesh)
        bpy.context.scene.collection.objects.link(obj)
    obj=bpy.data.objects["uv-normal"]
    obj.select_set(True);bpy.context.view_layer.objects.active=obj
    bpy.ops.ed.undo_push(message="Original per-corner UV")
    obj.data.uv_layers["UVMap"].uv[0].vector=(0.25,0.5)
    bpy.ops.ed.undo_push(message="Edited per-corner UV")
    assert uv_tangent_record(obj.data)[2]!=crc["normal"]
    assert "FINISHED" in bpy.ops.ed.undo()
    assert uv_tangent_record(bpy.data.objects["uv-normal"].data)[2]==crc["normal"]
    graph_name="capability-cycles"
    with tempfile.TemporaryDirectory() as temporary:
        file=Path(temporary)/"capability.blend"
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(file))
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(file))
        for name in crc:
            assert uv_tangent_record(bpy.data.objects["uv-"+name].data)[2]==crc[name]
        mat=bpy.data.objects[graph_name].data.materials[0]
        assert json.loads(mat["reachin_optics_capabilities"])["engine_capabilities"]==graph_receipt
    print("BLENDER_UV_CORNER_TANGENT_PASS "+json.dumps({"crc32":crc,"corners":6,"reference_api":"deprecated_test_only","undo":True,"reopen":True}))


def minimal_transmission_glb(path):
    pos=struct.pack("<9f",0,0,0,1,0,0,0,1,0)
    indices=struct.pack("<3H",0,1,2)
    payload=pos+indices+b"\0\0"
    doc={"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
         "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
         "buffers":[{"byteLength":len(payload)}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":len(pos),"target":34962},
             {"buffer":0,"byteOffset":len(pos),"byteLength":len(indices),"target":34963}],
         "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
             {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
         "extensionsUsed":["KHR_materials_transmission"],"materials":[{"extensions":{"KHR_materials_transmission":{"transmissionFactor":0.42}}}]}
    encoded=json.dumps(doc,separators=(",",":")).encode();encoded+=b" "*(-len(encoded)%4)
    path.write_bytes(struct.pack("<4sII",b"glTF",2,12+8+len(encoded)+8+len(payload))+
        struct.pack("<I4s",len(encoded),b"JSON")+encoded+struct.pack("<I4s",len(payload),b"BIN\0")+payload)


def material_state():
    mesh,=[o for o in bpy.data.objects if o.type=="MESH"]
    mat,=mesh.data.materials
    bsdf,=[n for n in mat.node_tree.nodes if n.type=="BSDF_PRINCIPLED"]
    thin, trans=bsdf.inputs["Thin Wall"],bsdf.inputs["Transmission Weight"]
    return (thin.default_value,trans.default_value,thin.is_linked,trans.is_linked,mat.use_raytrace_refraction)


def legacy_checks():
    # Exercise the actual generated template source without requiring Rust/FFI.
    text=(ROOT/"crates/reachin-export/src/templates.rs").read_text(encoding="utf-8")
    importer=text.split('pub const BLENDER_IMPORT_PY: &str = r#"',1)[1].split('"#;',1)[0]
    with tempfile.TemporaryDirectory() as temporary:
        root=Path(temporary);glb=root/"stocking_lod0.glb";minimal_transmission_glb(glb)
        script=root/"import_blender.py";script.write_text(importer,encoding="utf-8")
        bpy.ops.wm.read_factory_settings(use_empty=True)
        assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(glb))
        raw=material_state();assert abs(raw[1]-0.42)<1e-6 and raw[4],raw
        ext={"denier":20.0,"stretch_power":1.35,"fresnel_beta":1.05,"absorption_k":0.021}
        meta=root/"openpbr_material.json"
        cases=( ("valid_true",{"geometry_thin_walled":True,"stocking_ext":ext},(True,0.0,False,False,False)),
                ("valid_false",{"geometry_thin_walled":False,"stocking_ext":ext},(False,0.0,False,False,False)),
                ("invalid_flag",{"geometry_thin_walled":1,"stocking_ext":ext},raw),
                ("invalid_ext",{"geometry_thin_walled":True,"stocking_ext":{**ext,"denier":True}},raw),
                ("invalid_denier",{"geometry_thin_walled":True,"stocking_ext":{**ext,"denier":-20.0}},raw),
                ("invalid_stretch",{"geometry_thin_walled":True,"stocking_ext":{**ext,"stretch_power":0.0}},raw),
                ("invalid_beta",{"geometry_thin_walled":True,"stocking_ext":{**ext,"fresnel_beta":-0.1}},raw),
                ("invalid_absorption",{"geometry_thin_walled":False,"stocking_ext":{**ext,"absorption_k":-0.001}},raw),
                ("valid_zero_beta_absorption",{"geometry_thin_walled":True,"stocking_ext":{**ext,"fresnel_beta":0.0,"absorption_k":0.0}},(True,0.0,False,False,False)),
                ("non_object",[],raw),("malformed_json","{invalid",raw),("absent",None,raw))
        rows=[]
        for label,value,expected in cases:
            if value is None:meta.unlink()
            else:meta.write_text(value if label=="malformed_json" else json.dumps(value),encoding="utf-8")
            bpy.ops.wm.read_factory_settings(use_empty=True)
            runpy.run_path(str(script),run_name="__main__")
            actual=material_state();assert actual==expected,(label,actual,expected)
            rows.append({"case":label,"transmission":actual[1],"refraction":actual[4]})
        print("BLENDER_LEGACY_REFRACTION_PASS "+json.dumps({"raw":raw,"cases":rows}))


if __name__ == "__main__":
    _, receipt = graph_checks()
    geometry_checks(receipt)
    legacy_checks()
