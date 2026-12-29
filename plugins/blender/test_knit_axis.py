"""Render parity and persistence of the native Mikk-space knit axis.

Run with Blender --background --factory-startup --threads 2
--python-exit-code 1 --python plugins/blender/test_knit_axis.py.
"""

from __future__ import annotations

import math
import sys
import tempfile
from array import array
from pathlib import Path

import bpy
from mathutils import Vector


sys.path.insert(0, str(Path(__file__).resolve().parent))
from reachin_stockings import materials
from render_cycles_optics import make_camera, setup_cycles


GRID = 64
WIDTH = 192
HEIGHT = 144
ANISOTROPY = 0.85


def rgba_tile(data: bytes, *, color_space: int = 0) -> dict:
    return {
        "width": GRID,
        "height": GRID,
        "channels": 4,
        "color_space": color_space,
        "bytes": data,
    }


def specimen_mesh(name: str, row: float, uv_angle: float = 0.0,
                  scale: tuple[float, float, float] = (1, 1, 1)) -> bpy.types.Object:
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(
        [(x / scale[0], (row + y) / scale[1], 0) for y in (-1, 1) for x in (-2, 0, 2)], [],
        [(0, 1, 4), (0, 4, 3), (1, 2, 5), (1, 5, 4)],
    )
    uv = mesh.uv_layers.new(name="UVMap")
    coords = (
        (0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1),
        (0, 1), (1, 1), (1, 0), (0, 1), (1, 0), (0, 0),
    )
    c, s = math.cos(uv_angle), math.sin(uv_angle)
    for loop, (u, v) in zip(uv.data, coords):
        loop.uv = (c * u + s * v, -s * u + c * v)
    mesh.update()
    mesh.calc_tangents(uvmap=uv.name)
    signs = tuple(loop.bitangent_sign for loop in mesh.loops)
    assert signs == (1.0,) * 6 + (-1.0,) * 6, signs
    # The shared geometric edge at x=0 is deliberately split in UV, not in topology.
    for loop, sign in zip(mesh.loops, signs):
        v = Vector(loop.tangent)
        world = Vector((v.x * scale[0], v.y * scale[1], v.z * scale[2])).normalized()
        assert (world - Vector((c, sign * s, 0))).length < 1e-6, world
    mesh.free_tangents()
    obj = bpy.data.objects.new(name, mesh)
    obj.scale = scale
    bpy.context.scene.collection.objects.link(obj)
    return obj


def specimen_material(name: str, axis: dict | None, has_tangents: bool = True):
    material = bpy.data.materials.new(name)
    textures = {
        "micro_detail_normal": rgba_tile(bytes((128, 128, 255, 255)) * GRID**2),
        "micro_knit_axis": axis,
    }
    _, caps = materials._build_material_nodes(
        material, [], {
            "base_color": [0.08] * 3,
            "specular_roughness": 0.25,
            "specular_roughness_anisotropy": ANISOTROPY,
        }, {}, textures, has_tangents, False, (1, 1, 1),
    )
    return material, caps["tangent_mode"]


def principled(mat):
    return next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")


def check_fallbacks(axis):
    missing, mode = specimen_material("Missing axis", None)
    assert mode == "uv_tangent_anisotropic" and not principled(missing).inputs["Anisotropic"].is_linked
    assert principled(missing).inputs["Tangent"].links[0].from_node.type == "TANGENT"
    bad_data = {**axis, "color_space": 1}
    bad, mode = specimen_material("Nonlinear axis", bad_data)
    assert mode == "uv_tangent_anisotropic" and not principled(bad).inputs["Anisotropic"].is_linked
    no_tangent, mode = specimen_material("Missing tangent", axis, has_tangents=False)
    assert mode == "isotropic_fallback_no_tangents" and not principled(no_tangent).inputs["Tangent"].is_linked
    assert principled(no_tangent).inputs["Anisotropic"].default_value == 0.0


def instrument_axis(mat):
    bsdf = principled(mat)
    tree = mat.node_tree
    tangent = bsdf.inputs["Tangent"].links[0].from_socket
    strength = bsdf.inputs["Anisotropic"].links[0].from_socket
    frame = tree.nodes.new("ShaderNodeVectorMath")
    frame.operation = "MULTIPLY_ADD"
    tree.links.new(tangent, frame.inputs[0])
    frame.inputs[1].default_value = (0.5, 0.5, 0.5)
    frame.inputs[2].default_value = (0.5, 0.5, 0.5)
    split = tree.nodes.new("ShaderNodeSeparateXYZ")
    tree.links.new(frame.outputs["Vector"], split.inputs[0])
    combine = tree.nodes.new("ShaderNodeCombineXYZ")
    tree.links.new(split.outputs["X"], combine.inputs["X"])
    tree.links.new(split.outputs["Y"], combine.inputs["Y"])
    tree.links.new(strength, combine.inputs["Z"])
    emitter = tree.nodes.new("ShaderNodeEmission")
    tree.links.new(combine.outputs["Vector"], emitter.inputs["Color"])
    output = next(n for n in tree.nodes if n.type == "OUTPUT_MATERIAL")
    tree.links.new(emitter.outputs["Emission"], output.inputs["Surface"])


def read_render(path: Path, pixels: list[tuple[int, int]]) -> list[Vector]:
    scene = bpy.context.scene
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    img = bpy.data.images.load(str(path), check_existing=False)
    width, height = map(int, img.size)
    data = array("f", [0.0]) * (width * height * 4)
    img.pixels.foreach_get(data)
    bpy.data.images.remove(img)
    out = []
    for px, py in pixels:
        total = Vector((0, 0, 0))
        for y in range(py - 3, py + 4):
            for x in range(px - 3, px + 4):
                i = (x + y * width) * 4
                total += Vector(data[i:i + 3])
        out.append(total / 49)
    return out


def norm_xy(rgb):
    return Vector((2 * rgb.x - 1, 2 * rgb.y - 1))


def close_axis(rgb, target):
    vector = norm_xy(rgb)
    assert abs(vector.length - 1.0) < 1e-4, vector
    assert abs(vector.dot(Vector(target))) > 1.0 - 1e-5, (vector, target)


def parity_and_filtering(tmp: Path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    setup_cycles(scene, WIDTH, HEIGHT, 4, raw=True)
    cam = make_camera("Axis camera", (0, 0, 9), (0, 0, 0))
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = 8
    scene.camera = cam
    theta2 = (191, 18)
    a45 = rgba_tile(bytes((128, 255, 255, 255)) * GRID**2)
    a2 = rgba_tile(bytes((*theta2, 255, 255)) * GRID**2)
    striped = bytes((128, 255, 255, 255, 128, 1, 255, 255)) * (GRID**2 // 2)
    cancelled = rgba_tile(striped)
    check_fallbacks(a45)
    for name, y, tile in (("Uniform +45", -2, a45), ("Second angle", 0, a2), ("Cancellation", 2, cancelled)):
        mesh = specimen_mesh(name, y)
        mat, mode = specimen_material(name, tile)
        assert mode == "micro_knit_axis"
        if name == "Cancellation":
            # Force the center between opposed doubled-angle texels. Angle
            # interpolation would give an oriented result, moment filtering must not.
            image = next(n for n in mat.node_tree.nodes if n.label.startswith("Knit axis ("))
            vector = mat.node_tree.nodes.new("ShaderNodeCombineXYZ")
            vector.inputs["X"].default_value = 0.5
            vector.inputs["Y"].default_value = 0.5
            mat.node_tree.links.new(vector.outputs["Vector"], image.inputs["Vector"])
        mesh.data.materials.append(mat)
        instrument_axis(mat)

    points = [(x, y) for y in (24, 72, 120) for x in (70, 122)]
    actual = read_render(tmp / "axis.exr", points)
    theta = 0.5 * math.atan2(theta2[1] - 128, theta2[0] - 128)
    for i, a in enumerate((math.pi / 4, theta)):
        for j, sign in enumerate((1, -1)):
            sample = actual[i * 2 + j]
            close_axis(sample, (math.cos(a), sign * math.sin(a)))
            expected = min(1.0, ANISOTROPY * (
                1 if i == 0 else math.hypot(theta2[0] - 128, theta2[1] - 128) / 127
            ))
            assert abs(sample.z - expected) < 1e-4, sample
    assert all(abs(sample.z) < 1e-5 for sample in actual[4:]), actual
    print(f"Knit axis actual Cycles vectors: {[tuple(v) for v in actual]}")


def world_transform_equivalence(tmp: Path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    setup_cycles(scene, WIDTH, WIDTH, 4, raw=True)
    cam = make_camera("World equivalence camera", (0, 0, 10), (0, 0, 0))
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = 8
    scene.camera = cam
    mat, mode = specimen_material("World equivalence", rgba_tile(bytes((128, 255, 255, 255)) * GRID**2))
    assert mode == "micro_knit_axis"
    chart_angle = math.pi / 6
    rows = ((-3, 0.0, (1, 1, 1)), (-1, 0.0, (2, 1, 1)),
            (1, chart_angle, (1, 1, 1)), (3, chart_angle, (2, 1, 1)))
    for i, (row, angle, scale) in enumerate(rows):
        obj = specimen_mesh(f"Equivalent world chart {i}", row, uv_angle=angle, scale=scale)
        obj.data.materials.append(mat)
    instrument_axis(mat)
    points = [(x, y) for y in (24, 72, 120, 168) for x in (70, 122)]
    samples = read_render(tmp / "world-axis.exr", points)
    for i, (_, a, _) in enumerate(rows):
        phi = a + math.pi / 4
        for j, sign in enumerate((1, -1)):
            rgb = samples[i * 2 + j]
            close_axis(rgb, (math.cos(phi), sign * math.sin(phi)))
            assert abs(rgb.z - ANISOTROPY) < 1e-4, rgb
    print(f"Knit axis equivalent world geometry: {[tuple(norm_xy(rgb)) for rgb in samples]}")

    # Negative control: transforming the already combined local tangent
    # as a normal rotates the +45° world axis to 63.435° under (2,1,1).
    map_node = mat.node_tree.nodes.new("ShaderNodeNormalMap")
    map_node.space = "TANGENT"
    map_node.uv_map = "UVMap"
    q = 0.5 + 0.5 / math.sqrt(2)
    map_node.inputs["Color"].default_value = (q, q, 0.5, 1)
    mat.node_tree.links.new(map_node.outputs["Normal"], principled(mat).inputs["Tangent"])
    instrument_axis(mat)
    mutant = read_render(tmp / "normal-only-axis.exr", points)
    close_axis(mutant[0], (math.cos(math.pi / 4), math.sin(math.pi / 4)))
    angle = math.atan(2)
    close_axis(mutant[2], (math.cos(angle), math.sin(angle)))
    close_axis(mutant[3], (math.cos(angle), -math.sin(angle)))
    assert abs(norm_xy(mutant[2]).dot(Vector((2**-0.5, 2**-0.5)))) < 0.97, mutant
    print(f"Knit axis normal-only mutant, nonuniform scale: {[tuple(norm_xy(rgb)) for rgb in mutant[2:4]]}")


def glossy_response_after_reopen(tmp: Path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    setup_cycles(scene, 128, 64, 16, raw=True)
    cam = make_camera("BRDF camera", (0, 0, 8), (0, 0, 0))
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = 5
    scene.camera = cam
    obj = specimen_mesh("BRDF mirrored", 0)
    mat, mode = specimen_material("BRDF knit axis", rgba_tile(bytes((128, 255, 255, 255)) * GRID**2))
    assert mode == "micro_knit_axis"
    obj.data.materials.append(mat)
    sun_data = bpy.data.lights.new("BRDF sweep", "SUN")
    sun_data.energy = 2.0
    sun_data.angle = 0.001
    sun = bpy.data.objects.new("BRDF sweep", sun_data)
    scene.collection.objects.link(sun)
    project = tmp / "knit_axis.blend"
    assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(project))
    assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(project))
    mat = bpy.data.materials["BRDF knit axis"]
    assert all(node.image.packed_file for node in mat.node_tree.nodes if node.type == "TEX_IMAGE")
    assert principled(mat).inputs["Tangent"].links[0].from_node.label == "Knit axis in world"
    assert principled(mat).inputs["Anisotropic Rotation"].default_value == 0.0
    sun = bpy.data.objects["BRDF sweep"]
    def sweep(label):
        radiance = []
        for i, sign in enumerate((1, -1)):
            direction = Vector((-0.2, sign * -0.2, -1))
            sun.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
            values = read_render(tmp / f"{label}{i}.exr", [(38, 32), (90, 32)])
            radiance.append([sum(v) / 3 for v in values])
        return radiance

    radiance = sweep("native")
    left_delta = radiance[0][0] - radiance[1][0]
    right_delta = radiance[0][1] - radiance[1][1]
    assert left_delta * right_delta < 0.0 and min(abs(left_delta), abs(right_delta)) > 0.01, radiance
    assert max(abs(radiance[0][0] - radiance[1][1]), abs(radiance[0][1] - radiance[1][0])) < 0.015, radiance
    print(f"Knit axis actual Cycles BRDF sweep (opposite lobes): {radiance}")

    # Negative control: the old scalar rotation applies +45° (or the same
    # line at +225°) on both charts; the mirror predicate must reject it.
    bsdf = principled(mat)
    tangent = next(n for n in mat.node_tree.nodes if n.type == "TANGENT")
    mat.node_tree.links.new(tangent.outputs["Tangent"], bsdf.inputs["Tangent"])
    bsdf.inputs["Anisotropic Rotation"].default_value = 0.625
    mutant = sweep("unsigned")
    delta0 = mutant[0][0] - mutant[1][0]
    delta1 = mutant[0][1] - mutant[1][1]
    assert delta0 * delta1 > 0.0 and min(abs(delta0), abs(delta1)) > 0.01, mutant
    print(f"Knit axis scalar-rotation mutant (same-sided lobes): {mutant}")


def optics_bump_isolation(tmp: Path):
    """A tilted sheet has constant optical depth even with a varying bump."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    setup_cycles(scene, 128, 128, 16, raw=True)
    cam = make_camera("Optical depth", (0, 0, 2), (0, 0, 0))
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = 0.055
    scene.camera = cam
    obj = specimen_mesh("Mirrored optical sheet", 0)
    for vertex in obj.data.vertices:
        vertex.co *= 0.025
    obj.rotation_euler[1] = math.radians(60)
    size = 256
    row = [int(32768 + 12000 * math.sin(math.tau * 16 * i / size)) for i in range(size)]
    info = dict(result_flags=1, texture_resolution=size, optics_v1_width=size, optics_v1_height=size)
    textures = {
        "optics_v1": dict(width=size, height=size, channels=3, color_space=0,
                          bytes=bytes((180, 120, 0)) * size**2),
        "displacement_u16": dict(width=size, height=size, values=row * size),
    }
    mat = bpy.data.materials.new("Optics with relief")
    materials._build_material_nodes(mat, [], {}, info, textures, True, False, (1, 1, 1))
    obj.data.materials.append(mat)
    tree = mat.node_tree
    output, = [n for n in tree.nodes if n.type == "OUTPUT_MATERIAL"]
    opacity = principled(mat).inputs["Alpha"].links[0].from_socket
    emitter = tree.nodes.new("ShaderNodeEmission")
    tree.links.new(opacity, emitter.inputs["Color"])
    tree.links.new(emitter.outputs[0], output.inputs["Surface"])
    expected = (180 / 255) * (1 - (120 / 180) ** (0.5 ** -1.05))
    points = [(x, 64) for x in range(16, 113, 3)]
    def error(label):
        samples = read_render(tmp / f"{label}.exr", points)
        return max(abs(rgb.x - expected) for rgb in samples)

    assert error("with-relief") < 1e-5
    # Force the old coupling. A disconnected or inactive bump would pass
    # the analytic check above and fail this negative control.
    group = opacity.node.node_tree
    geo, = [n for n in group.nodes if n.type == "NEW_GEOMETRY"]
    dot, = [n for n in group.nodes if n.label == "N dot V"]
    group.links.new(geo.outputs["Normal"], dot.inputs[0])
    assert error("coupled") > 0.02
    output.inputs["Displacement"].links[0].from_node.inputs["Scale"].default_value = 0
    assert error("zero-relief") < 1e-5


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="reachin-knit-axis-") as out:
        parity_and_filtering(Path(out))
        world_transform_equivalence(Path(out))
        glossy_response_after_reopen(Path(out))
        optics_bump_isolation(Path(out))
    print(f"BLENDER_KNIT_AXIS_PASS blender={bpy.app.version_string}")
