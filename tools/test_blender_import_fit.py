"""Native Blender check for the material bridge preserving the GLB fit.

blender -b --python-exit-code 1 -P tools/test_blender_import_fit.py -- <export-dir> <builtin-body.obj>
"""

import json
import runpy
import shutil
import struct
import sys
import tempfile
from collections import Counter
from pathlib import Path

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree


def stocking():
    meshes = [obj for obj in bpy.context.scene.objects if obj.type == "MESH" and obj.material_slots]
    garment, = meshes
    return garment


def evaluated_mesh(obj):
    bpy.context.view_layer.update()
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    mesh = evaluated.to_mesh()
    try:
        mesh.calc_loop_triangles()
        return (
            [tuple(evaluated.matrix_world @ vertex.co) for vertex in mesh.vertices],
            [tuple(triangle.vertices) for triangle in mesh.loop_triangles],
        )
    finally:
        evaluated.to_mesh_clear()


def posed_mesh(obj):
    rig, = [modifier.object for modifier in obj.modifiers if modifier.type == "ARMATURE"]
    shin = rig.pose.bones["calf_l"]
    shin.rotation_mode = "XYZ"
    shin.rotation_euler.x = 0.55
    result = evaluated_mesh(obj)
    shin.rotation_euler.x = 0.0
    return result


def body_tree(path):
    vertices, faces = [], []
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "v":
            vertices.append(tuple(map(float, parts[1:4])))
        elif parts[0] == "f":
            faces.append(tuple(int(part.split("/")[0]) - 1 for part in parts[1:]))
    xs, ys, _ = zip(*vertices)
    x_center = (max(xs) + min(xs)) / 2
    floor_y = min(ys)
    assert 0.8 < max(ys) - floor_y < 1.3, "Expected a bundled CC0 body in meters"
    body = [(x - x_center, -z, y - floor_y) for x, y, z in vertices]
    mesh = bpy.data.meshes.new("Fit test body")
    try:
        mesh.from_pydata(body, [], faces)
        mesh.calc_loop_triangles()
        return BVHTree.FromPolygons(
            body, [tuple(triangle.vertices) for triangle in mesh.loop_triangles], all_triangles=True,
        )
    finally:
        bpy.data.meshes.remove(mesh)


def front_rays(stock, body, camera_position):
    cloth = BVHTree.FromPolygons(*stock, all_triangles=True)
    width, height, scale = 416, 576, 1.07
    camera = Vector(camera_position)
    axes = (Vector((0, 0, 0.48)) - camera).to_track_quat("-Z", "Y").to_matrix()
    forward, up, right = (axes @ Vector(axis) for axis in ((0, 0, -1), (0, 1, 0), (1, 0, 0)))
    counts = Counter(shared=0, body_front_gt_0_2mm=0)
    for row in range(int(0.18 * height), int(0.86 * height), 2):
        for col in range(0, int(0.99 * width), 2):
            origin = (
                camera
                + ((col + 0.5) / width - 0.5) * (scale * width / height) * right
                + (0.5 - (row + 0.5) / height) * scale * up
            )
            body_distance = body.ray_cast(origin, forward, 8)[3]
            cloth_distance = cloth.ray_cast(origin, forward, 8)[3]
            if body_distance is not None and cloth_distance is not None:
                counts["shared"] += 1
                counts["body_front_gt_0_2mm"] += cloth_distance - body_distance > 0.0002
    assert counts["shared"] > 1000, "Body and stocking must overlap the fixed testing views"
    return counts


def material_links(garment):
    material, = [slot.material for slot in garment.material_slots]
    nodes = material.node_tree.nodes
    principled, = [node for node in nodes if node.type == "BSDF_PRINCIPLED"]
    output, = [node for node in nodes if node.type == "OUTPUT_MATERIAL"]
    return tuple(bool(socket.links) for socket in (
        principled.inputs["Base Color"], principled.inputs["Alpha"],
        principled.inputs["Normal"], output.inputs["Displacement"],
    ))


def thin_wall_state(garment):
    material, = [slot.material for slot in garment.material_slots]
    bsdf, = [node for node in material.node_tree.nodes if node.type == "BSDF_PRINCIPLED"]
    thin, transmission = bsdf.inputs["Thin Wall"], bsdf.inputs["Transmission Weight"]
    return (thin.default_value, transmission.default_value, thin.is_linked, transmission.is_linked,
            material.use_raytrace_refraction)


def transmission_mutant(source, target):
    """Change only the test GLB's material JSON; leave binary geometry untouched."""
    raw = source.read_bytes()
    magic, version, length = struct.unpack_from("<4sII", raw)
    size, kind = struct.unpack_from("<I4s", raw, 12)
    assert (magic, version, length, kind) == (b"glTF", 2, len(raw), b"JSON")
    doc = json.loads(raw[20:20 + size])
    material, = doc["materials"]
    used = doc.setdefault("extensionsUsed", [])
    if "KHR_materials_transmission" not in used:
        used.append("KHR_materials_transmission")
    material.setdefault("extensions", {})["KHR_materials_transmission"] = {"transmissionFactor": 0.42}
    encoded = json.dumps(doc, separators=(",", ":")).encode("utf-8")
    encoded += b" " * (-len(encoded) % 4)
    tail = raw[20 + size:]
    target.write_bytes(
        struct.pack("<4sIII4s", b"glTF", 2, 20 + len(encoded) + len(tail), len(encoded), b"JSON")
        + encoded + tail
    )


def thin_wall_controls(package, source_rest):
    metadata = json.loads((package / "openpbr_material.json").read_text(encoding="utf-8"))
    assert type(metadata["geometry_thin_walled"]) is bool
    with tempfile.TemporaryDirectory() as temporary:
        variant = Path(temporary) / "package"
        shutil.copytree(package, variant)
        mutant = variant / "stocking_lod0.glb"
        transmission_mutant(package / "stocking_lod0.glb", mutant)
        bpy.ops.wm.read_factory_settings(use_empty=True)
        assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(mutant))
        raw_state = thin_wall_state(stocking())
        assert abs(raw_state[1] - 0.42) < 1e-6 and not raw_state[3] and raw_state[4], raw_state
        p = variant / "openpbr_material.json"
        wrong_ext = {**metadata["stocking_ext"], "denier": True}
        rows = []
        for label, value, expected in (
            ("authored_true", {**metadata, "geometry_thin_walled": True}, (True, 0.0, False, False, False)),
            ("authored_false", {**metadata, "geometry_thin_walled": False}, (False, 0.0, False, False, False)),
            ("invalid_integer_flag", {**metadata, "geometry_thin_walled": 1}, raw_state),
            ("invalid_extension", {**metadata, "stocking_ext": wrong_ext}, raw_state),
            ("invalid_denier", {**metadata, "stocking_ext": {**metadata["stocking_ext"], "denier": -20.0}}, raw_state),
            ("invalid_stretch", {**metadata, "stocking_ext": {**metadata["stocking_ext"], "stretch_power": 0.0}}, raw_state),
            ("invalid_beta", {**metadata, "stocking_ext": {**metadata["stocking_ext"], "fresnel_beta": -0.1}}, raw_state),
            ("invalid_absorption", {**metadata, "stocking_ext": {**metadata["stocking_ext"], "absorption_k": -0.001}}, raw_state),
            ("valid_zero_beta_absorption", {**metadata, "geometry_thin_walled": True, "stocking_ext": {**metadata["stocking_ext"], "fresnel_beta": 0.0, "absorption_k": 0.0}}, (True, 0.0, False, False, False)),
            ("non_object_metadata", [], raw_state),
            ("malformed_json", "{invalid", raw_state),
            ("absent_metadata", None, raw_state),
        ):
            if value is None:
                p.unlink()
            elif label == "malformed_json":
                p.write_text(value, encoding="utf-8")
            else:
                p.write_text(json.dumps(value), encoding="utf-8")
            bpy.ops.wm.read_factory_settings(use_empty=True)
            runpy.run_path(str(variant / "import_blender.py"), run_name="__main__")
            garment = stocking()
            state = thin_wall_state(garment)
            assert state == expected, (label, state, expected)
            assert evaluated_mesh(garment) == source_rest
            rows.append({"case": label, "Thin Wall": state[0], "Transmission Weight": state[1], "use_raytrace_refraction": state[4]})
        print("BLENDER_LEGACY_THIN_WALL_PASS " + json.dumps({"control": raw_state, "cases": rows}))


def main():
    package, body_path = (Path(value).resolve() for value in sys.argv[sys.argv.index("--") + 1:])
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(package / "stocking_lod0.glb"))
    plain = stocking()
    source_rest, source_posed = evaluated_mesh(plain), posed_mesh(plain)
    assert source_rest != source_posed, "The armature test must actually deform the garment"

    bpy.ops.wm.read_factory_settings(use_empty=True)
    runpy.run_path(str(package / "import_blender.py"), run_name="__main__")
    imported = stocking()
    imported_rest = evaluated_mesh(imported)
    body = body_tree(body_path)
    for view, camera in (("front", (0.55, -2.6, 0.66)), ("oblique", (1.35, -2.3, 0.83))):
        raw_rays = front_rays(source_rest, body, camera)
        imported_rays = front_rays(imported_rest, body, camera)
        print(json.dumps(dict(view=view, raw=dict(raw_rays), imported=dict(imported_rays))))
        assert imported_rays == raw_rays, f"Material import changed the fit in the {view} view"

    assert imported_rest == source_rest, "Material import must not change evaluated rest geometry"
    assert posed_mesh(imported) == source_posed, "Material import must not change evaluated posed geometry"
    assert all(material_links(imported)), "Material bridge must still wire color, opacity, normals and displacement"
    material = json.loads((package / "openpbr_material.json").read_text(encoding="utf-8"))
    assert type(material["geometry_thin_walled"]) is bool
    expected_sheet = (material["geometry_thin_walled"], 0.0, False, False, False)
    assert thin_wall_state(imported) == expected_sheet
    with tempfile.TemporaryDirectory() as temporary:
        scene = str(Path(temporary) / "fit.blend")
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=scene)
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=scene)
        reopened = stocking()
        assert evaluated_mesh(reopened) == source_rest, "Saved scene no longer matches exported fit"
        assert all(material_links(reopened)), "Material links were lost on save/reopen"
        assert thin_wall_state(reopened) == expected_sheet
    thin_wall_controls(package, source_rest)
    print("Blender fit regression passed")


if __name__ == "__main__":
    main()
