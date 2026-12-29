"""Small distributable smoke fixture. Synthetic tubes are not production mannequin or reference evidence."""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).parent))
from capture import SCHEMA, filehash


def test_shell(name, radius):
    vertices = []
    faces = []
    n = 12
    for x in [-0.22, 0.22]:
        offset = len(vertices)
        for z in (0.0, 0.092, 0.22, 0.45, 0.62, 0.9):
            for j in range(n):
                angle = 2 * math.pi * j / n
                vertices.append(
                    (x + radius * math.cos(angle), radius * math.sin(angle), z)
                )
        for k in range(5):
            for j in range(n):
                i = offset + k * n + j
                h = offset + k * n + (j + 1) % n
                faces.append((i, h, h + n))
                faces.append((i, h + n, i + n))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def run(out, projection):
    out.mkdir(parents=True, exist_ok=False)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    body = test_shell("Body", 0.09)
    stock = test_shell("Stock", 0.095)
    mat = bpy.data.materials.new("Smoke material")
    mat.use_nodes = True
    stock.data.materials.append(mat)
    bs = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bs.inputs["Base Color"].default_value = (0.18, 0.025, 0.01, 1)
    bpy.ops.mesh.primitive_cube_add(size=0.12, location=(0.22, -0.12, 0.81))
    skirt = bpy.context.object
    skirt.name = "Occluder"
    cam = bpy.data.cameras.new("Smoke camera")
    cam.type = projection
    cam.ortho_scale = 1.12
    obj = bpy.data.objects.new("Camera", cam)
    scene.collection.objects.link(obj)
    scene.camera = obj
    obj.location = (0.1, -1.9, 0.54)
    obj.rotation_euler = (
        (Vector((0, 0, 0.45)) - obj.location).to_track_quat("-Z", "Y").to_euler()
    )
    scene.render.resolution_x = 80
    scene.render.resolution_y = 96
    bpy.context.preferences.filepaths.save_version = 0
    data = dict(
        schema=SCHEMA,
        sample="PUBLIC_SMOKE_" + projection,
        mannequin=body.name,
        garment=stock.name,
        target_m=[0, 0, 0.45],
        skirt_shadow_objects=[skirt.name],
        original_full_lod_attempt={"status": "not_applicable"},
        sources={},
    )
    for key, rough in (("native", 0.24), ("material", 0.72)):
        bs.inputs["Roughness"].default_value = rough
        path = out / (key + ".blend")
        bpy.ops.wm.save_as_mainfile(filepath=str(path))
        rec = out / (key + ".json")
        rec.write_text(json.dumps(dict(roughness=rough)))
        data["sources"][key] = dict(
            blend=path.name,
            blend_sha256=filehash(path),
            recipe=rec.name,
            recipe_sha256=filehash(rec),
            generator="authored-synthetic-demo",
            material="roughness " + str(rough),
        )
    (out / "fixture.json").write_text(json.dumps(data, indent=2) + "\n")


p = argparse.ArgumentParser(description=__doc__)
p.add_argument("out", type=Path)
p.add_argument("--projection", choices=["PERSP", "ORTHO"], required=True)
args = p.parse_args(sys.argv[sys.argv.index("--") + 1 :])
run(args.out.resolve(), args.projection)
