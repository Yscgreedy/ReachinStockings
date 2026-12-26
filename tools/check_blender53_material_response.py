"""Native synthetic Blender 5.3 tint response and standard glTF axis diagnosis.

Run: blender -b --factory-startup -t 2 --python-exit-code 1 \
  -P tools/check_blender53_material_response.py
No DLL, user assets, render overrides on the shipped material, or material
calibration. The only deliberate graph mutation is the labelled native 90-degree
control that diagnoses the GLB axis convention; production defaults do not change.
"""
from __future__ import annotations

from array import array
import json
import math
from pathlib import Path
import struct
import sys
import tempfile

import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "plugins" / "blender"))
import reachin_stockings  # noqa: E402
from reachin_stockings import materials  # noqa: E402

SIZE = 48
SAMPLES = 64
SEED = 17
ROI_HALF = 4
BASE = {
    "base_color": [0.0, 0.0, 0.0],
    "base_metalness": 0.0,
    "base_diffuse_roughness": 0.0,
    "specular_ior": 1.5,
    "specular_weight": 1.0,
    "specular_roughness": 0.30,
    "specular_roughness_anisotropy": 0.0,
    "coat_weight": 0.0,
    "fuzz_weight": 0.0,
    "geometry_opacity": 1.0,
    "geometry_thin_walled": False,
}
CORNERS = (
    (-0.5, -0.5, 0.0), (0.5, -0.5, 0.0),
    (0.5, 0.5, 0.0), (-0.5, 0.5, 0.0),
)
TRIANGLES = ((0, 1, 2), (0, 2, 3))
PROBED_SOCKETS = (
    "Base Color", "Metallic", "Roughness", "IOR", "Alpha", "Thin Wall",
    "Diffuse Roughness", "Subsurface Weight", "Specular IOR Level",
    "Specular Tint", "Anisotropic", "Anisotropic Rotation", "Tangent",
    "Transmission Weight", "Coat Weight", "Coat Roughness", "Sheen Weight",
    "Sheen Roughness",
)


def setup():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if bpy.app.version[:2] != (5, 3):
        raise RuntimeError("This fixed native regression targets Blender 5.3")
    if bpy.data.colorspace.working_space_interop_id != "lin_rec709_scene":
        raise RuntimeError("The frozen material coupon requires Linear Rec.709")
    reachin_stockings.register()
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("Black world")
    scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.0
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = SAMPLES
    scene.cycles.seed = SEED
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_denoising = False
    scene.cycles.max_bounces = 2
    scene.cycles.diffuse_bounces = 0
    scene.cycles.glossy_bounces = 1
    scene.render.use_compositing = False
    scene.render.resolution_x = scene.render.resolution_y = SIZE
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.color_mode = "RGBA"
    scene.view_settings.view_transform = "Raw"
    scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0
    cam = bpy.data.objects.new("Camera", bpy.data.cameras.new("Camera"))
    scene.collection.objects.link(cam)
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = 0.28
    scene.camera = cam
    light_data = bpy.data.lights.new("White area", "AREA")
    light = bpy.data.objects.new("White area", light_data)
    light_data.shape = "DISK"
    light_data.size = 0.16
    light_data.energy = 25.0
    scene.collection.objects.link(light)
    return scene, cam, light


def set_pose(obj, polar_deg, azimuth_deg, distance=2.0):
    theta, phi = map(math.radians, (polar_deg, azimuth_deg))
    obj.location = distance * Vector((
        math.sin(theta) * math.cos(phi), math.sin(theta) * math.sin(phi), math.cos(theta),
    ))
    obj.rotation_euler = (-obj.location).to_track_quat("-Z", "Y").to_euler()


def native(name, overrides):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(CORNERS, [], TRIANGLES)
    uv = mesh.uv_layers.new(name="UVMap")
    uv.uv.foreach_set("vector", [
        value for loop in mesh.loops for value in
        (CORNERS[loop.vertex_index][0] + 0.5, CORNERS[loop.vertex_index][1] + 0.5)
    ])
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    _, caps = materials.on_stocking_generated(obj, {**BASE, **overrides}, {}, {})
    assert caps["optics_mode"] == "scalar_opacity_fallback"
    assert caps["normal_mode"] == "mesh_normals_only"
    return obj


def principled(obj):
    material, = obj.data.materials
    node, = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    return node


def state(obj):
    node = principled(obj)
    out = {}
    for key in PROBED_SOCKETS:
        sock = node.inputs[key]
        if sock.is_linked:
            link, = sock.links
            out[key] = ("linked", link.from_node.bl_idname, link.from_socket.name)
        else:
            value = sock.default_value
            if not isinstance(value, (bool, int, float)):
                value = tuple(value)
            out[key] = ("constant", value)
    return out


def render(scene, cam, light, specimens, target, path, *, view, key, azimuth):
    for obj in specimens:
        obj.hide_render = obj != target
    set_pose(cam, view, azimuth)
    set_pose(light, key, azimuth)
    scene.render.filepath = str(path)
    assert "FINISHED" in bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(str(path), check_existing=False)
    try:
        assert tuple(image.size) == (SIZE, SIZE)
        data = array("f", [0.0]) * (SIZE * SIZE * 4)
        image.pixels.foreach_get(data)
        assert all(math.isfinite(value) for value in data)
        ids = [4 * (y * SIZE + x)
               for y in range(SIZE // 2 - ROI_HALF, SIZE // 2 + ROI_HALF)
               for x in range(SIZE // 2 - ROI_HALF, SIZE // 2 + ROI_HALF)]
        rgb = [sum(data[i + k] for i in ids) / len(ids) for k in range(3)]
        assert min(rgb) >= -1e-7, rgb
        return rgb
    finally:
        bpy.data.images.remove(image)


def relative_error(a, b):
    scale = max(max(map(abs, a)), max(map(abs, b)), 1e-8)
    return max(abs(x - y) for x, y in zip(a, b)) / scale


def tint_probe(scene, cam, light, temporary):
    inputs = {
        "implicit": {},
        "white": {"specular_color": [1.0, 1.0, 1.0]},
        "warm": {"specular_color": [0.8, 0.25, 0.05]},
        "cool": {"specular_color": [0.05, 0.25, 0.8]},
        "zero_tint": {"specular_color": [0.0, 0.0, 0.0]},
        "zero_weight": {"specular_weight": 0.0, "specular_color": [1.0, 1.0, 1.0]},
    }
    objects = {key: native(f"tint_{key}", values) for key, values in inputs.items()}
    graphs = {key: state(obj) for key, obj in objects.items()}
    assert graphs["implicit"] == graphs["white"]
    for name in ("warm", "cool", "zero_tint", "white"):
        actual = graphs[name]["Specular Tint"]
        assert actual[0] == "constant"
        assert max(abs(x-y) for x, y in zip(actual[1], [*inputs[name]["specular_color"], 1.0])) < 1e-6
        changed = {socket for socket in graphs["white"] if graphs[name][socket] != graphs["white"][socket]}
        assert changed == (set() if name == "white" else {"Specular Tint"}), (name, changed)
    assert {k for k in graphs["white"] if graphs["zero_weight"][k] != graphs["white"][k]} == {"Specular IOR Level"}
    specimens = list(objects.values())
    colors = {
        name: render(scene, cam, light, specimens, obj, temporary / f"tint_{name}.exr",
                     view=-12.0, key=12.0, azimuth=0.0)
        for name, obj in objects.items()
    }
    reverse = render(scene, cam, light, specimens, objects["warm"], temporary / "warm_reverse.exr",
                     view=12.0, key=-12.0, azimuth=0.0)
    white, warm, cool = (colors[k] for k in ("white", "warm", "cool"))
    assert min(white) > 1e-4, colors
    assert relative_error(colors["implicit"], white) < 0.03, colors
    # Check actual directional color rather than assume the host tint implements
    # the complete OpenPBR BRDF or removes grazing reflection.
    nw = [a / b for a, b in zip(warm, white)]
    nc = [a / b for a, b in zip(cool, white)]
    assert nw[0] > nw[1] > nw[2] and nw[0] - nw[2] > 0.15, (nw, colors)
    assert nc[2] > nc[1] > nc[0] and nc[2] - nc[0] > 0.15, (nc, colors)
    assert relative_error(nw, nc[::-1]) < 0.08, (nw, nc)
    assert max(colors["zero_tint"]) < max(white) * 0.30, colors
    assert max(colors["zero_weight"]) < max(white) * 0.30, colors
    assert relative_error(warm, reverse) < 0.08, (warm, reverse)
    for obj in specimens:
        obj.hide_render = True
    return {"graphs": graphs, "rgb": colors, "warm_reverse": reverse,
            "warm_normalized": nw, "cool_normalized": nc}


def write_gltf_axis_fixture(path):
    """A standards-only GLB with exactly the same UV plane, no Reachin extras."""

    bin_data = bytearray()
    views, accessors = [], []

    def accessor(values, fmt, ctype, kind, count, **kwargs):
        while len(bin_data) % 4:
            bin_data.append(0)
        offset = len(bin_data)
        payload = struct.pack("<" + fmt * len(values), *values)
        bin_data.extend(payload)
        view_index = len(views)
        views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(payload)})
        index = len(accessors)
        accessors.append({"bufferView": view_index, "componentType": ctype,
                          "count": count, "type": kind, **kwargs})
        return index

    # Blender(X,Y,Z) -> glTF(X,Z,-Y), with a flipped V file convention.
    positions = [value for x, y, z in CORNERS for value in (x, z, -y)]
    uv = [value for x, y, _ in CORNERS for value in (x + 0.5, 0.5 - y)]
    attrs = {
        "POSITION": accessor(positions, "f", 5126, "VEC3", 4,
                             min=[-0.5, 0.0, -0.5], max=[0.5, 0.0, 0.5]),
        "NORMAL": accessor([0.0, 1.0, 0.0] * 4, "f", 5126, "VEC3", 4),
        "TEXCOORD_0": accessor(uv, "f", 5126, "VEC2", 4),
        "TANGENT": accessor([1.0, 0.0, 0.0, -1.0] * 4, "f", 5126, "VEC4", 4),
    }
    indices = accessor([x for tri in TRIANGLES for x in tri], "H", 5123, "SCALAR", 6,
                       min=[0], max=[3])
    while len(bin_data) % 4:
        bin_data.append(0)
    document = {
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_materials_anisotropy"],
        "buffers": [{"byteLength": len(bin_data)}],
        "bufferViews": views, "accessors": accessors,
        "meshes": [{"primitives": [{"attributes": attrs, "indices": indices, "material": 0}]}],
        "materials": [{
            "name": "Standard Axis",
            "alphaMode": "BLEND", "doubleSided": True,
            "pbrMetallicRoughness": {"baseColorFactor": [0, 0, 0, 1],
                                     "metallicFactor": 0.0, "roughnessFactor": 0.3},
            "extensions": {"KHR_materials_anisotropy": {
                "anisotropyStrength": 0.8, "anisotropyRotation": math.pi / 2.0,
            }},
        }],
        "nodes": [{"name": "AxisCoupon", "mesh": 0}],
        "scenes": [{"nodes": [0]}], "scene": 0,
    }
    raw = json.dumps(document, separators=(",", ":")).encode("utf-8")
    raw += b" " * (-len(raw) % 4)
    path.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(raw) + len(bin_data)) +
                     struct.pack("<I4s", len(raw), b"JSON") + raw +
                     struct.pack("<I4s", len(bin_data), b"BIN\0") + bin_data)


def verify_plane(obj):
    uv = obj.data.uv_layers.active
    assert uv is not None
    assert len(obj.data.polygons) == 2
    obj.data.calc_tangents(uvmap=uv.name)
    rows = []
    for loop in obj.data.loops:
        point = obj.matrix_world @ obj.data.vertices[loop.vertex_index].co
        uv_value = uv.uv[loop.index].vector
        world_tangent = (obj.matrix_world.to_3x3() @ loop.tangent).normalized()
        assert abs(point.z) < 1e-6
        assert abs(abs(point.x) - 0.5) < 1e-6 and abs(abs(point.y) - 0.5) < 1e-6
        assert abs(uv_value.x - (point.x + 0.5)) < 1e-6
        assert abs(uv_value.y - (point.y + 0.5)) < 1e-6
        assert (world_tangent - Vector((1, 0, 0))).length < 1e-6
        rows.append({"p": list(point), "uv": list(uv_value),
                     "tangent": list(world_tangent), "sign": loop.bitangent_sign})
    obj.data.free_tangents()
    return rows


def axis_probe(scene, cam, light, temporary):
    native_uv = native("native_uv_axis", {"specular_roughness_anisotropy": 0.8})
    native_rot = native("native_rotated_control", {"specular_roughness_anisotropy": 0.8})
    # Explicit labelled QA control only; never mutate a user or production material.
    principled(native_rot).inputs["Anisotropic Rotation"].default_value = 0.25
    isotropic = native("native_isotropic_control", {})
    path = temporary / "axis.glb"
    write_gltf_axis_fixture(path)
    prior = set(bpy.data.objects)
    assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(path))
    imported, = [obj for obj in bpy.data.objects if obj not in prior and obj.type == "MESH"]
    # Independent imported-material clone, with only its tangent source changed.
    # This is a diagnostic intervention, never applied to the actual imported asset.
    explicit = imported.copy()
    explicit.data = imported.data.copy()
    explicit.data.materials[0] = imported.data.materials[0].copy()
    scene.collection.objects.link(explicit)
    assert explicit.data.materials[0] != imported.data.materials[0]
    bsdf = principled(explicit)
    tree = bsdf.id_data
    tangent = tree.nodes.new("ShaderNodeTangent")
    tangent.direction_type = "UV_MAP"
    tangent.uv_map = explicit.data.uv_layers.active.name
    tree.links.new(tangent.outputs["Tangent"], bsdf.inputs["Tangent"])
    specimens = {"native_uv": native_uv, "native_rotated": native_rot,
                 "isotropic": isotropic, "standard_glb": imported,
                 "standard_glb_explicit_uv_control": explicit}
    frames = {name: verify_plane(obj) for name, obj in specimens.items()}
    graphs = {name: state(obj) for name, obj in specimens.items()}
    assert graphs["native_uv"]["Tangent"] == ("linked", "ShaderNodeTangent", "Tangent")
    assert graphs["native_uv"]["Anisotropic Rotation"] == ("constant", 0.0)
    assert abs(graphs["standard_glb"]["Anisotropic Rotation"][1] - 0.25) < 1e-6
    assert not principled(imported).inputs["Tangent"].is_linked
    assert abs(graphs["standard_glb"]["Anisotropic"][1] - 0.8) < 1e-6
    # A camera on the normal and a tilted light distinguish anisotropic width
    # away from the specular center. Keep the geometry, UV basis and light fixed.
    profiles = {}
    for name, obj in specimens.items():
        values = [render(scene, cam, light, list(specimens.values()), obj,
                         temporary / f"axis_{name}_{azimuth}.exr",
                         view=0.0, key=18.0, azimuth=azimuth)
                  for azimuth in (0, 45, 90)]
        profile = [sum(rgb) / 3 for rgb in values]
        assert max(profile) > 1e-6 and min(profile) >= 0, (name, profile)
        profiles[name] = profile

    def signed_contrast(profile):
        return (profile[0] - profile[2]) / max(max(profile), 1e-8)

    signed = {name: signed_contrast(profile) for name, profile in profiles.items()}
    # Demand positive rotated/isotropic controls, not an assumed direction of
    # the implicit glTF tangent. The latter is an observation; leave defaults.
    assert abs(signed["native_uv"]) > 0.15, (profiles, signed)
    assert abs(signed["native_rotated"]) > 0.15, (profiles, signed)
    assert signed["native_uv"] * signed["native_rotated"] < 0, (profiles, signed)
    assert abs(signed["isotropic"]) < 0.08, (profiles, signed)
    normalized = {k: [v / max(p) for v in p] for k, p in profiles.items()}
    different_rotation_context = max(abs(a-b) for a, b in zip(
        normalized["standard_glb"], normalized["native_uv"]))
    same_rotation_delta = max(abs(a-b) for a, b in zip(
        normalized["standard_glb"], normalized["native_rotated"]))
    raw_vs_explicit = max(abs(a-b) for a, b in zip(
        normalized["standard_glb"], normalized["standard_glb_explicit_uv_control"]))
    restored_delta = max(abs(a-b) for a, b in zip(normalized["standard_glb_explicit_uv_control"],
                                                normalized["native_rotated"]))
    # Keep this an observation, not a claim of physical parity or a changed default.
    # A directional response difference is established by the measured profile,
    # even when the three angle samples cannot locate the implicit tangent.
    observed = ("different_angular_profile_at_same_rotation"
                if same_rotation_delta > 0.15 and raw_vs_explicit > 0.15 else "not_resolved_by_coupon")
    intervention = ("explicit_uv_control_matches_native_rotated_profile" if restored_delta < 0.08
                    else "explicit_uv_control_does_not_resolve_difference")
    assert graphs["standard_glb_explicit_uv_control"]["Tangent"] == ("linked", "ShaderNodeTangent", "Tangent")
    assert not principled(imported).inputs["Tangent"].is_linked
    assert {k for k in graphs["standard_glb"]
            if graphs["standard_glb_explicit_uv_control"][k] != graphs["standard_glb"][k]} == {"Tangent"}
    return {"graphs": graphs, "frames": frames, "azimuth_deg": [0, 45, 90],
            "linear_mean_rgb": profiles, "signed_contrast": signed,
            "raw_vs_native_uv_different_rotation_context": different_rotation_context,
            "raw_vs_native_rotated_same_rotation_delta": same_rotation_delta,
            "raw_vs_explicit_uv_control_same_rotation_delta": raw_vs_explicit,
            "explicit_uv_control_delta_vs_native_rotated": restored_delta,
            "observation": observed, "intervention": intervention,
            "scope": "synthetic standard glTF import vs native; no direction-field or default edit"}


def main():
    scene, cam, light = setup()
    with tempfile.TemporaryDirectory(prefix="reachin53-material-response-") as directory:
        temporary = Path(directory)
        tint = tint_probe(scene, cam, light, temporary)
        axis = axis_probe(scene, cam, light, temporary)
    print("BLENDER53_MATERIAL_RESPONSE_PASS " + json.dumps({
        "blender": bpy.app.version_string, "device": "Cycles CPU",
        "working_space": bpy.data.colorspace.working_space_interop_id,
        "samples": SAMPLES, "seed": SEED, "size": SIZE,
        "tint": tint, "axis": axis,
    }, allow_nan=False, sort_keys=True))


if __name__ == "__main__":
    main()
