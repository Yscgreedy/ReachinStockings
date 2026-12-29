"""Private host entry for build_certified_stack_blender.py; never edits an existing project."""
from __future__ import annotations

from array import array
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import runpy
import sys

import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from stack253_fixture import read_fixture

COLORS = {"inner": [0.038, 0.037, 0.043], "outer": [0.55, 0.48, 0.52]}


def install(staging, library):
    archive = runpy.run_path(str(ROOT / "plugins/blender/build_zip.py"))["build_zip"](
        staging / "addon.zip", library)
    if bpy.ops.preferences.addon_install(filepath=str(archive)) != {"FINISHED"}:
        raise RuntimeError("Cannot install packaged addon")
    if bpy.ops.preferences.addon_enable(module="reachin_stockings") != {"FINISHED"}:
        raise RuntimeError("Cannot enable packaged addon")
    from reachin_stockings import abi
    core, loaded, _ = abi.load_library()
    sha = hashlib.sha256(library.read_bytes()).hexdigest()
    if hashlib.sha256(loaded.read_bytes()).hexdigest() != sha:
        raise ValueError("Installed FFI differs from requested binary")
    return core, sha


def native_piece(chart, piece):
    # One Blender vertex per certified physical point. UV seam copies stay per loop.
    pos = [(x, -z, y) for x, y, z in piece["middle"]]
    corners, source = chart["indices"], chart["physical"]
    triangles = [tuple(source[i] for i in corners[k:k+3]) for k in range(0,len(corners),3)]
    label = "Stack253." + piece["id"]
    mesh = bpy.data.meshes.new(label)
    mesh.from_pydata(pos, [], triangles)
    mesh.polygons.foreach_set("use_smooth", [True] * len(triangles))
    uv = mesh.uv_layers.new(name="UVMap")
    uv.uv.foreach_set("vector", [x for i in corners for x in chart["uv"][i]])
    # Loop-domain attributes retain distinct chart values on opposite sides of the seam.
    for attr, field in (("reachin_stretch","stretch"), ("reachin_s_param","s")):
        values = mesh.attributes.new(attr, "FLOAT", "CORNER").data
        values.foreach_set("value", [chart[field][i] for i in corners])
    mesh.update()
    mesh.calc_tangents(uvmap="UVMap")
    # Compare all host positions, faces and per-loop data, not only the seam's first corner.
    if (array("f", (x for vertex in mesh.vertices for x in vertex.co))
        != array("f", (x for vertex in pos for x in vertex))
        or [tuple(p.vertices) for p in mesh.polygons] != triangles
        or array("f", (x for corner in uv.uv for x in corner.vector))
        != array("f", (x for i in corners for x in chart["uv"][i]))
        or any(array("f", (v.value for v in mesh.attributes[attr].data))
               != array("f", (chart[field][i] for i in corners))
               for attr, field in (("reachin_stretch", "stretch"), ("reachin_s_param", "s")))):
        raise ValueError("Blender mesh layout changed the certified physical/UV binding")
    obj = bpy.data.objects.new(label, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj["stack253_role"] = piece["id"]
    obj["stack253_order"] = piece["order"]
    return obj


def native_material(lib, obj, base_recipe):
    from reachin_stockings import abi, materials, recipe as adapter
    recipe = deepcopy(base_recipe)
    # Appearance demonstrations on one frozen mechanical fixture, not measured textile inputs.
    recipe["textile"]["base_color"] = COLORS[obj["stack253_role"]]
    recipe["export"]["macro_resolution"] = 256
    recipe["export"]["optics_v1"] = True
    text = json.dumps(recipe, separators=(",",":"), allow_nan=False)
    with abi.generate_static_assets(lib,text) as h:
        info = h.info()
        surface = h.material()
        images = {name:h.texture_u8(getattr(abi, "REACHIN_TEXTURE_" + key))
                  for name,key in (("base_color","BASE_COLOR"),("normal","NORMAL"),("orm","ORM"),
                                   ("micro_detail_normal","MICRO_DETAIL_NORMAL"),
                                   ("optics_v1","OPTICS_V1"))}
        images["displacement_u16"] = h.displacement_u16()
    if any(v is None for v in images.values()):
        raise RuntimeError(f"Missing native channels: {[k for k,v in images.items() if v is None]}; info={info}")
    scale = adapter.compute_micro_normal_scale(recipe, info["texture_resolution"],
        has_reference=bool(info["result_flags"] & abi.REACHIN_RESULT_HAS_REFERENCE))
    _, meta = materials.on_stocking_generated(obj, surface, info, images, has_tangents=True,
        normal_is_dx=bool(info["result_flags"] & abi.REACHIN_RESULT_NORMAL_DX),
        micro_normal_scale=scale)
    if meta["optics_mode"] != "optics_v1" or meta["normal_mode"] != "layered_macro_micro":
        raise RuntimeError("Unexpected material fallback")
    obj["stack253_material_recipe"] = text
    obj["stack253_optics_mode"] = meta["optics_mode"]


def stage(body, inner):
    scene = bpy.context.scene
    mesh = bpy.data.meshes.new("Stack253.UnmodifiedBody")
    vertices = [(x,-z,y) for x,y,z in body["positions"]]
    faces = body["indices"]
    mesh.from_pydata(vertices, [], list(zip(faces[::3], faces[1::3], faces[2::3])))
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    obj = bpy.data.objects.new(mesh.name, mesh)
    scene.collection.objects.link(obj)
    skin = bpy.data.materials.new("Stack253.Backing")
    skin.use_nodes = True
    skin.node_tree.nodes.get("Principled BSDF").inputs["Base Color"].default_value = (.49,.31,.235,1)
    skin.node_tree.nodes.get("Principled BSDF").inputs["Roughness"].default_value = .6
    mesh.materials.append(skin)
    lo, hi = Vector(inner.bound_box[0]), Vector(inner.bound_box[6])
    center = (lo + hi) / 2
    cam = bpy.data.objects.new("Stack253.Camera",bpy.data.cameras.new("Stack253.Camera"))
    scene.collection.objects.link(cam)
    cam.location = center + Vector((.42,-1.4,.18))
    cam.rotation_euler = (center-cam.location).to_track_quat("-Z","Y").to_euler()
    cam.data.type, cam.data.ortho_scale = "ORTHO", max(hi.z-lo.z,hi.x-lo.x,hi.y-lo.y)*1.18
    cam.data.clip_start = .005
    scene.camera = cam
    for label,offset,energy,size in (("Key",(.65,-1,.75),85,.7),("Fill",(-.65,-.2,.35),34,.65)):
        data = bpy.data.lights.new("Stack253."+label,"AREA")
        light = bpy.data.objects.new(data.name,data); scene.collection.objects.link(light)
        data.energy, data.shape, data.size = energy,"DISK",size
        light.location = center + Vector(offset)
        light.rotation_euler = (center-light.location).to_track_quat("-Z","Y").to_euler()
    world = bpy.data.worlds.new("Stack253.World"); scene.world = world
    world.use_nodes = True
    bg = world.node_tree.nodes.get("Background")
    bg.inputs[0].default_value = (.55,.59,.65,1); bg.inputs[1].default_value = .35
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"; scene.cycles.samples = 64
    scene.cycles.use_denoising = False; scene.cycles.use_adaptive_sampling = False
    scene.cycles.seed = 23; scene.cycles.transparent_max_bounces = 16
    scene.render.resolution_x, scene.render.resolution_y, scene.render.resolution_percentage = 320,400,100
    scene.render.use_compositing = False
    scene.view_settings.view_transform = "AgX"


def main():
    if not bpy.app.background or bpy.app.version[:2] != (5,3) or bpy.data.filepath:
        raise RuntimeError("Use an isolated Blender 5.3 background process")
    fixture_arg, library_arg, target_arg, raw_pin = sys.argv[sys.argv.index("--")+1:]
    fixture, library, target = (Path(s).resolve() for s in (fixture_arg, library_arg, target_arg))
    if target.exists():
        raise ValueError("Existing output")
    receipt, identity = read_fixture(fixture, raw_pin)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    core, sha = install(target.parent, library)
    bpy.context.scene.render.engine = "CYCLES"
    parts = []
    for piece in receipt["pieces"]:
        obj = native_piece(receipt["chart"], piece)
        native_material(core, obj, receipt["recipe"])
        parts.append(obj)
    bpy.context.view_layer.update()
    stage(receipt["body"], parts[0])
    bpy.context.scene["stack253_fixture_sha256"] = identity["raw_sha256"]
    bpy.context.scene["stack253_fixture_identity"] = json.dumps(identity, sort_keys=True)
    bpy.context.scene["stack253_ffi_sha256"] = sha
    bpy.context.scene["stack253_geometric_lease"] = json.dumps(receipt["lease"],sort_keys=True)
    bpy.context.scene["stack253_scope"] = "Static #253 fixture, not general same-leg generation"
    if not all(im.packed_file for im in bpy.data.images if im.type == "IMAGE"):
        raise RuntimeError("External image in packed delivery")
    if bpy.ops.wm.save_as_mainfile(filepath=str(target)) != {"FINISHED"}:
        raise RuntimeError("Cannot save packed scene")


if __name__ == "__main__":
    main()
