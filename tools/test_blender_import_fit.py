"""Native Blender check for the material bridge preserving the GLB fit.

blender -b --python-exit-code 1 -P tools/test_blender_import_fit.py -- <export-dir> <builtin-body.obj>
"""

import json
import math
import zlib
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


def optics_png(path, resolution, rgb):
    """Write an exact RGB8 control, without color-management or a PNG dependency."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    header = struct.pack(">IIBBBBB", resolution, resolution, 8, 2, 0, 0, 0)
    raw = (bytes([0]) + bytes(rgb) * resolution) * resolution
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                     + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def measure_managed_opacity(group, tmp, rgb, suffix):
    """Exercise the actual managed shader group's numerical response in Cycles."""
    image = next(n.image for n in group.nodes if n.type == "TEX_IMAGE")
    control = bpy.data.images.new("Control", 1, 1, alpha=True)
    control.colorspace_settings.name = "Non-Color"
    control.pixels.foreach_set([*(v / 255.0 for v in rgb), 1.0])
    image_node = next(n for n in group.nodes if n.type == "TEX_IMAGE")
    image_node.image = control
    previous = bpy.context.window.scene
    scene = bpy.data.scenes.new("Managed opacity probe")
    bpy.context.window.scene = scene
    try:
        scene.render.engine = "CYCLES"
        scene.cycles.device = "CPU"
        scene.cycles.samples = 2
        scene.cycles.use_denoising = False
        scene.render.resolution_x = scene.render.resolution_y = 16
        scene.render.resolution_percentage = 100
        scene.render.image_settings.file_format = "OPEN_EXR"
        scene.render.image_settings.color_mode = "RGB"
        scene.render.image_settings.color_depth = "32"
        scene.render.image_settings.exr_codec = "ZIP"
        mesh = bpy.data.meshes.new("Opacity coupon")
        mesh.from_pydata([(-2, -2, 0), (2, -2, 0), (2, 2, 0), (-2, 2, 0)], [], [(0, 1, 2, 3)])
        uv_name = next((n.uv_map for n in group.nodes if n.type == "NORMAL_MAP"), "UVMap")
        uv_layer = mesh.uv_layers.new(name=uv_name or "UVMap")
        uv_layer.data.foreach_set("uv", [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0])
        mesh.update()
        plane = bpy.data.objects.new("Opacity coupon", mesh)
        scene.collection.objects.link(plane)
        mat = bpy.data.materials.new("Opacity coupon")
        mat.use_nodes = True
        tree = mat.node_tree
        tree.nodes.clear()
        layer = tree.nodes.new("ShaderNodeGroup")
        layer.node_tree = group
        layer.inputs["UV"].default_value = (0.5, 0.5, 0)
        layer.inputs["Baked Alpha"].default_value = 0.42
        emission = tree.nodes.new("ShaderNodeEmission")
        output = tree.nodes.new("ShaderNodeOutputMaterial")
        tree.links.new(layer.outputs["Opacity"], emission.inputs["Color"])
        tree.links.new(emission.outputs[0], output.inputs["Surface"])
        plane.data.materials.append(mat)
        # Use a flat orthographic coupon at 60 degrees, so all central viewing
        # rays have dot(N,V)=0.5, independent of pixel/sample position.
        camera = bpy.data.objects.new("Probe camera", bpy.data.cameras.new("Probe camera"))
        scene.collection.objects.link(camera)
        camera.location = (math.sqrt(3), 0, 1)
        camera.rotation_euler = (-camera.location).to_track_quat("-Z", "Y").to_euler()
        camera.data.type = "ORTHO"
        camera.data.ortho_scale = 0.2
        scene.camera = camera
        path = tmp / (suffix + ".exr")
        scene.render.filepath = str(path)
        bpy.ops.render.render(write_still=True)
        rendered = bpy.data.images.load(str(path), check_existing=False)
        try:
            return float(rendered.pixels[4 * (8 * 16 + 8)])
        finally:
            bpy.data.images.remove(rendered)
    finally:
        image_node.image = image
        bpy.context.window.scene = previous
        bpy.data.scenes.remove(scene)
        bpy.data.images.remove(control)


def managed_optics_controls(package):
    with tempfile.TemporaryDirectory() as temporary:
        tmp = Path(temporary)
        variant = tmp / "asset"
        shutil.copytree(package, variant)
        manifest_path = variant / "manifest.json"
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        resolution = manifest["macro_resolution"]
        assert 256 <= resolution <= 1024
        descriptor = {
            "version": 1, "encoding": "linear_rgb8", "file": "textures/OpticsV1.png",
            "channels": {"r": "dynamic_projected_coverage",
                         "g": "covered_transmission_at_normal_incidence",
                         "b": "static_opacity"},
            "stretch": "baked_rest_fit", "min_abs_ndotv": 0.09,
        }
        good = (160, 80, 32)
        optics_png(variant / "textures" / "OpticsV1.png", resolution, good)
        rows = []
        for beta in (0.0, 1.05, -0.1):
            manifest["optics"] = {**descriptor, "fresnel_beta": beta}
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            bpy.ops.wm.read_factory_settings(use_empty=True)
            runpy.run_path(str(variant / "import_blender.py"), run_name="__main__")
            garment = stocking()
            tree = garment.data.materials[0].node_tree
            bsdf, = [n for n in tree.nodes if n.type == "BSDF_PRINCIPLED"]
            alpha_source = bsdf.inputs["Alpha"].links[0].from_node
            if beta < 0:
                assert alpha_source.type == "TEX_IMAGE"
                rows.append({"beta": beta, "legacy_alpha": True})
                continue
            assert alpha_source.label == "Reachin Optics V1 (replaces baked alpha)"
            fallback_link, = alpha_source.inputs["Baked Alpha"].links
            assert fallback_link.from_node.type == "TEX_IMAGE"
            assert fallback_link.from_socket.name == "Alpha"
            # Isolate the actual imported shader graph from garment lights, UVs,
            # and geometry; all colors are exact synthetic non-color fixtures.
            group = alpha_source.node_tree.copy()
            try:
                for name, rgb in (("valid", good), ("opaque", (160, 0, 32)),
                                  ("bad_g", (80, 160, 32)), ("bad_partition", (230, 120, 80))):
                    r, g, b = (c / 255.0 for c in rgb)
                    expected = 0.42 if g > r or r + b > 1.0 else b + r * (1.0 - (g/r)**(0.5**(-beta)))
                    actual = measure_managed_opacity(group, tmp, rgb, f"{beta}_{name}")
                    assert abs(actual - expected) < 0.003, (beta, name, actual, expected)
                    rows.append({"beta": beta, "case": name, "expected": expected, "actual": actual})
            finally:
                bpy.data.node_groups.remove(group)
        print("BLENDER_MANAGED_OPTICS_V1_PASS " + json.dumps(rows))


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
    managed_optics_controls(package)
    print("Blender fit regression passed")


if __name__ == "__main__":
    main()
