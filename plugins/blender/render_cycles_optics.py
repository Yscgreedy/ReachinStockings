"""Background Cycles optical verification and render script for Issue #66.

Run with an isolated BLENDER_USER_RESOURCES directory:
  TMP=$(mktemp -d)
  BLENDER_USER_RESOURCES="$TMP" blender --background --factory-startup --python-exit-code 1 \
    --python plugins/blender/render_cycles_optics.py -- \
    --lib target/release/libreachin_ffi.dylib \
    --out target/blender-cycles-optics
  rm -rf "$TMP"
"""

from __future__ import annotations

import argparse
import copy
import json
import math
import os
import runpy
import sys
import tempfile
from pathlib import Path

import bpy
from mathutils import Vector

REPO_ROOT = Path(__file__).resolve().parents[2]
FIXTURE_RECIPE = REPO_ROOT / "validation" / "asset-v1" / "black.rsk.json"
BUNDLED_OBJ = REPO_ROOT / "crates" / "reachin-body" / "assets" / "mannequins" / "cc0_female_lower.obj"

# #60 calf sample pixel (top-left origin in 512x512 map)
CALF_PX = (223, 405)
TEX_RES = 512


def load_obj_z_up(path: Path, name: str) -> bpy.types.Object:
    verts = []
    faces = []
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "v":
            x, y, z = map(float, parts[1:4])
            verts.append((x, -z, y))
        elif parts[0] == "f":
            faces.append(tuple(int(p.split("/")[0]) - 1 for p in parts[1:]))
    mesh = bpy.data.meshes.new(f"{name}_Mesh")
    mesh.from_pydata(verts, [], faces)
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def setup_cycles(scene: bpy.types.Scene, width: int, height: int, samples: int, raw: bool = False) -> None:
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.use_denoising = False
    scene.cycles.transparent_max_bounces = 8
    scene.render.resolution_x = width
    scene.render.resolution_y = height
    scene.render.resolution_percentage = 100
    scene.view_settings.exposure = 0.0
    if raw:
        scene.view_settings.view_transform = "Raw"
        scene.render.image_settings.file_format = "OPEN_EXR"
        scene.render.image_settings.color_depth = "32"
        scene.render.image_settings.color_mode = "RGBA"
    else:
        scene.view_settings.view_transform = "AgX"
        scene.render.image_settings.file_format = "PNG"
        scene.render.image_settings.color_mode = "RGBA"


def make_camera(name: str, location: tuple[float, float, float], target: tuple[float, float, float], lens: float = 50.0) -> bpy.types.Object:
    cam_data = bpy.data.cameras.new(name)
    cam_data.lens = lens
    cam_obj = bpy.data.objects.new(name, cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    cam_obj.location = Vector(location)
    direction = Vector(target) - cam_obj.location
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    return cam_obj


def make_strip_light(name: str, location: tuple[float, float, float], target: tuple[float, float, float], energy: float, size_x: float = 0.35, size_y: float = 1.6) -> bpy.types.Object:
    ld = bpy.data.lights.new(name, type="AREA")
    ld.shape = "RECTANGLE"
    ld.size = size_x
    ld.size_y = size_y
    ld.energy = energy
    lo = bpy.data.objects.new(name, ld)
    bpy.context.scene.collection.objects.link(lo)
    lo.location = Vector(location)
    lo.rotation_euler = (Vector(target) - lo.location).to_track_quat("-Z", "Y").to_euler()
    return lo


def shader_tree(datablock):
    if datablock.node_tree is None:
        raise RuntimeError("Blender 5.3 shader node tree is unavailable")
    return datablock.node_tree


def material_image(mat, label):
    matches = [
        n.image for n in mat.node_tree.nodes
        if n.type == "TEX_IMAGE" and n.label.startswith(label)
    ]
    if label == "OpticsV1":
        matches += [
            tex.image for n in mat.node_tree.nodes if n.type == "GROUP"
            for tex in n.node_tree.nodes
            if tex.type == "TEX_IMAGE" and tex.label.startswith(label)
        ]
    return matches[0] if len(matches) == 1 else None


def read_center_linear_rgb(exr_path: Path) -> tuple[float, float, float]:
    img = bpy.data.images.load(str(exr_path), check_existing=False)
    try:
        w, h = img.size
        buf = [0.0] * (w * h * 4)
        img.pixels.foreach_get(buf)
        r = g = b = 0.0
        n = 0
        for y in range(h // 2 - 4, h // 2 + 4):
            for x in range(w // 2 - 4, w // 2 + 4):
                i = (y * w + x) * 4
                r += buf[i]
                g += buf[i + 1]
                b += buf[i + 2]
                n += 1
        return (r / n, g / n, b / n)
    finally:
        bpy.data.images.remove(img)


def measure_optics_v1_transmittance(
    tmp: Path,
    optics_img: bpy.types.Image,
    fresnel_beta: float,
    angle_deg: float,
    fallback_alpha: float = 1.0,
) -> float:
    """Measure pure Cycles linear transmittance of the Reachin Optics V1 node group."""
    from reachin_stockings import materials

    scene = bpy.data.scenes.new(f"OpticsProbe_{int(angle_deg)}")
    prev_scene = bpy.context.window.scene if bpy.context.window else bpy.context.scene
    if bpy.context.window:
        bpy.context.window.scene = scene
    setup_cycles(scene, 64, 64, samples=16, raw=True)

    world = bpy.data.worlds.new(f"ProbeWorld_{int(angle_deg)}")
    scene.world = world
    bg = shader_tree(world).nodes.get("Background")
    if bg:
        bg.inputs["Color"].default_value = (1.0, 1.0, 1.0, 1.0)
        bg.inputs["Strength"].default_value = 1.0

    # Flat plane facing +Z with UV pinned directly to the center of CALF_PX (223, 405).
    u = (CALF_PX[0] + 0.5) / TEX_RES
    v_blender = 1.0 - (CALF_PX[1] + 0.5) / TEX_RES
    mesh = bpy.data.meshes.new(f"Coupon_{int(angle_deg)}")
    mesh.from_pydata([(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    uv_layer.data.foreach_set("uv", [u, v_blender] * 4)
    mesh.update()
    plane = bpy.data.objects.new(f"Coupon_{int(angle_deg)}", mesh)
    scene.collection.objects.link(plane)

    mat = bpy.data.materials.new(f"ProbeMat_{int(angle_deg)}")
    tree = shader_tree(mat)
    nodes = tree.nodes
    links = tree.links
    nodes.clear()
    out_n = nodes.new("ShaderNodeOutputMaterial")
    mix_n = nodes.new("ShaderNodeMixShader")
    trans_n = nodes.new("ShaderNodeBsdfTransparent")
    trans_n.inputs["Color"].default_value = (1.0, 1.0, 1.0, 1.0)
    black_n = nodes.new("ShaderNodeEmission")
    black_n.inputs["Color"].default_value = (0.0, 0.0, 0.0, 1.0)
    black_n.inputs["Strength"].default_value = 0.0
    uv_n = nodes.new("ShaderNodeUVMap")
    uv_n.uv_map = "UVMap"
    og = materials._ensure_optics_v1_group(f"ProbeOptics_{int(angle_deg)}", optics_img)
    og_n = nodes.new("ShaderNodeGroup")
    og_n.node_tree = og
    og_n.inputs["Fresnel Beta"].default_value = fresnel_beta
    og_n.inputs["Min Cosine"].default_value = 0.09
    og_n.inputs["Baked Alpha"].default_value = fallback_alpha
    links.new(uv_n.outputs["UV"], og_n.inputs["UV"])
    links.new(og_n.outputs["Opacity"], mix_n.inputs["Fac"])
    links.new(trans_n.outputs["BSDF"], mix_n.inputs[1])
    links.new(black_n.outputs["Emission"], mix_n.inputs[2])
    links.new(mix_n.outputs["Shader"], out_n.inputs["Surface"])
    plane.data.materials.append(mat)

    rad = math.radians(angle_deg)
    cam = make_camera(
        f"ProbeCam_{int(angle_deg)}",
        (2.0 * math.sin(rad), 0.0, 2.0 * math.cos(rad)),
        (0.0, 0.0, 0.0),
        lens=85.0,
    )
    scene.collection.objects.unlink(cam) if cam.name in scene.collection.objects else None
    scene.collection.objects.link(cam)
    scene.camera = cam

    exr_path = tmp / f"optics_v1_{optics_img.name}_{int(angle_deg)}.exr"
    scene.render.filepath = str(exr_path)
    with bpy.context.temp_override(scene=scene):
        bpy.ops.render.render(write_still=True)
    rgb = read_center_linear_rgb(exr_path)
    if bpy.context.window and prev_scene and prev_scene.name in bpy.data.scenes:
        bpy.context.window.scene = prev_scene
    camera_data = cam.data
    bpy.data.objects.remove(plane, do_unlink=True)
    bpy.data.meshes.remove(mesh)
    bpy.data.materials.remove(mat)
    bpy.data.node_groups.remove(og)
    bpy.data.objects.remove(cam, do_unlink=True)
    bpy.data.cameras.remove(camera_data)
    bpy.data.scenes.remove(scene)
    bpy.data.worlds.remove(world)
    return float(rgb[0])


# Top to bottom in ABI row order. At U=.5 the two half-rows contribute equally.
# Baked alpha intentionally disagrees with valid V1 to expose double attenuation.
ALPHA_BANDS = (
    ("pore", (0, 0, 0), None),
    ("full", (255, 232, 0), None),
    ("opaque", (255, 0, 0), None),
    ("static", (0, 0, 172), None),
    ("filtered", (204, 153, 0), (0, 0, 102)),
    ("invalid_g", (67, 90, 0), None),
    ("invalid_partition", (203, 120, 128), None),
    ("partial", (204, 102, 0), (102, 102, 0)),
)


def expected_film_alpha(angle, beta, enabled):
    # Independent closed forms for the synthetic bands, after linear filtering.
    baked = 73 / 255
    if not enabled:
        return [baked] * len(ALPHA_BANDS)
    path = max(abs(math.cos(math.radians(angle))), 0.09) ** -beta
    return [0, 1 - (232 / 255) ** path, 1, 172 / 255,
            0.2 + 0.4 * (1 - 0.75 ** path), baked, baked, 0.6 * (1 - (2 / 3) ** path)]


def check_film_alpha(tmp, materials):
    """Read actual Principled film A, independent of illumination and RGB transport."""
    # Reuse the coupon header reader without retaining its tools search path.
    old_path = sys.path[:]
    try:
        exr_channels = runpy.run_path(str(REPO_ROOT / "tools/render_optical_coupon_blender.py"))["exr_channels"]
    finally:
        sys.path[:] = old_path
    scene = bpy.data.scenes.new("FilmAlpha")
    setup_cycles(scene, 128, 128, samples=32, raw=True)
    scene.cycles.use_adaptive_sampling = False
    scene.render.film_transparent = True
    camera = bpy.data.cameras.new("FilmAlpha")
    camera.type = "ORTHO"
    camera.ortho_scale = 2
    cam = bpy.data.objects.new("FilmAlpha", camera)
    scene.collection.objects.link(cam)
    scene.camera = cam
    scene.camera.location.z = 40
    mesh = bpy.data.meshes.new("FilmAlpha")
    # Even at 88 degrees the projected half-width exceeds one scene unit.
    mesh.from_pydata([(-32, -1, 0), (32, -1, 0), (32, 1, 0), (-32, 1, 0)], [], [(0, 1, 2, 3)])
    uv = mesh.uv_layers.new(name="UVMap")
    uv.data.foreach_set("uv", [0.5, 0, 0.5, 0, 0.5, 1, 0.5, 1])
    mesh.update()
    obj = bpy.data.objects.new("FilmAlpha", mesh)
    scene.collection.objects.link(obj)
    info = dict(result_flags=1, texture_resolution=256, optics_v1_width=256, optics_v1_height=256)
    base = dict(width=256, height=256, channels=4, color_space=1, bytes=bytes((19, 97, 181, 73)) * 65536)
    packed = b"".join((bytes(a) * 128 + bytes(b or a) * 128) * 32 for _, a, b in ALPHA_BANDS)
    optics = dict(width=256, height=256, channels=3, color_space=0, bytes=packed)
    rows = []
    for beta, spec, coat, enabled, angles in (
        (1.25, 0, 0, True, (0, 45, 75, 85, 88, 105)),
        (1.25, 1, 0, True, (75,)),
        (1.25, 0, 1, True, (75,)),
        (0, 0, 0, True, (85,)),
        (1.25, 0, 0, False, (85,)),
    ):
        textures = {"base_color": base}
        if enabled:
            textures["optics_v1"] = optics
        values = dict(stocking_ext={"fresnel_beta": beta}, specular_weight=spec, coat_weight=coat)
        materials.build_or_update_stocking_material(obj, values, info, textures, has_tangents=False)
        mat = mesh.materials[0]
        bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        for key, value in (("Specular IOR Level", spec / 2), ("Coat Weight", coat), ("Transmission Weight", 0)):
            assert not bsdf.inputs[key].is_linked and bsdf.inputs[key].default_value == value, key
        for angle in angles:
            obj.rotation_euler.y = math.radians(angle)
            path = tmp / f"film_alpha_{len(rows)}.exr"
            scene.render.filepath = str(path)
            bpy.ops.render.render(scene=scene.name, write_still=True)
            channels = exr_channels(path)
            assert channels == dict(R=2, G=2, B=2, A=2), channels  # OpenEXR FLOAT
            img = bpy.data.images.load(str(path), check_existing=False)
            try:
                assert tuple(img.size) == (128, 128)
                assert img.channels == 4 and img.is_float, (img.channels, img.is_float)
                capture = dict(resolution=list(img.size), samples=scene.cycles.samples,
                               film_transparent=scene.render.film_transparent,
                               channels=img.channels, is_float=img.is_float, exr_pixel_types=channels)
                pixels = [0.0] * (128 * 128 * 4)
                img.pixels.foreach_get(pixels)
            finally:
                bpy.data.images.remove(img)
            measured = {}
            targets = expected_film_alpha(angle, beta, enabled)
            for i, ((name, _, _), target) in enumerate(zip(ALPHA_BANDS, targets, strict=True)):
                # EXR is bottom-up. Exclude four rows around each band boundary.
                center = 120 - 16 * i
                alpha = sum(pixels[4 * (128 * y + x) + 3]
                            for y in range(center - 4, center + 4) for x in range(16, 112)) / (8 * 96)
                assert abs(alpha - target) <= 0.015, (angle, beta, spec, coat, enabled, name, alpha, target)
                measured[name] = dict(expected=target, film_alpha=alpha)
            rows.append(dict(angle_deg=angle, beta=beta, specular_weight=spec, coat_weight=coat,
                             optics_enabled=enabled, capture=capture, synthetic_bands=measured))
        mesh.materials.clear()
        materials.discard_unused_material(mat)
    bpy.data.objects.remove(obj, do_unlink=True)
    bpy.data.meshes.remove(mesh)
    bpy.data.objects.remove(scene.camera, do_unlink=True)
    bpy.data.cameras.remove(camera)
    bpy.data.scenes.remove(scene)
    return rows


def measure_principled_specular_coupon(
    tmp: Path,
    mat: bpy.types.Material,
    label: str,
    *, uv_radius: float = 0.0, light_size: float = 0.5,
) -> float:
    """Measure linear Cycles specular reflection of the addon-built Principled BSDF at -30/+30 deg."""
    scene = bpy.data.scenes.new(f"SpecProbe_{label}")
    setup_cycles(scene, 64, 64, samples=16, raw=True)
    world = bpy.data.worlds.new(f"SpecWorld_{label}")
    scene.world = world
    bg = shader_tree(world).nodes.get("Background")
    if bg:
        bg.inputs["Strength"].default_value = 0.0

    u = (CALF_PX[0] + 0.5) / TEX_RES
    v_blender = 1.0 - (CALF_PX[1] + 0.5) / TEX_RES
    mesh = bpy.data.meshes.new(f"SpecCoupon_{label}")
    mesh.from_pydata([(-0.5, -0.5, 0), (0.5, -0.5, 0), (0.5, 0.5, 0), (-0.5, 0.5, 0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    # A non-degenerate chart is essential for the Mikk tangent frame.
    uv_layer.data.foreach_set("uv", [
        c for x, y in ((-1, -1), (1, -1), (1, 1), (-1, 1))
        for c in (u + x * uv_radius, v_blender + y * uv_radius)
    ])
    mesh.update()
    plane = bpy.data.objects.new(f"SpecCoupon_{label}", mesh)
    plane.data.materials.append(mat)
    scene.collection.objects.link(plane)

    cam_rad = math.radians(-30.0)
    light_rad = math.radians(30.0)
    cam = make_camera(
        f"SpecCam_{label}",
        (1.5 * math.sin(cam_rad), 0.0, 1.5 * math.cos(cam_rad)),
        (0.0, 0.0, 0.0),
        lens=85.0,
    )
    scene.collection.objects.unlink(cam) if cam.name in scene.collection.objects else None
    scene.collection.objects.link(cam)
    scene.camera = cam

    ld = bpy.data.lights.new(f"SpecLight_{label}", type="AREA")
    ld.size = light_size
    ld.energy = 25.0
    lo = bpy.data.objects.new(f"SpecLight_{label}", ld)
    lo.location = Vector((2.0 * math.sin(light_rad), 0.0, 2.0 * math.cos(light_rad)))
    lo.rotation_euler = (Vector((0.0, 0.0, 0.0)) - lo.location).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(lo)

    exr_path = tmp / f"spec_{label}.exr"
    scene.render.filepath = str(exr_path)
    with bpy.context.temp_override(scene=scene):
        bpy.ops.render.render(write_still=True)
    rgb = read_center_linear_rgb(exr_path)
    camera_data = cam.data
    bpy.data.objects.remove(plane, do_unlink=True)
    bpy.data.meshes.remove(mesh)
    bpy.data.objects.remove(cam, do_unlink=True)
    bpy.data.cameras.remove(camera_data)
    bpy.data.objects.remove(lo, do_unlink=True)
    bpy.data.lights.remove(ld)
    bpy.data.scenes.remove(scene)
    bpy.data.worlds.remove(world)
    return float(0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2])


def check_highlight_controls(tmp):
    settings = bpy.context.scene.reachin_stockings
    old_axis = settings.micro_knit_axis
    source = tmp / "highlight.rsk.json"
    authored = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
    controls = dict(anisotropy_override=0.95, axis_rotation_override=0.0,
                    micro_normal_override=1.0, roughness_variation_override=1.0,
                    coat_weight_override=0.0, specular_roughness_override=0.35,
                    specular_weight_override=1.0, sheen=0.0)
    results = {}
    try:
        for label, patch in [
            ("base", {}), ("rotated", {"axis_rotation_override": 0.5}),
            ("isotropic", {"anisotropy_override": 0.0}),
            ("flat", {"micro_normal_override": 0.0}),
            ("uniform", {"roughness_variation_override": 0.0}),
        ]:
            authored["textile"].update(controls | patch)
            source.write_text(json.dumps(authored), encoding="utf-8")
            assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(source))
            settings.micro_knit_axis = True
            assert "FINISHED" in bpy.ops.reachin.generate_stocking()
            mat = settings.generated_bundled_object.data.materials[0]
            assert json.loads(mat["reachin_optics_capabilities"])["tangent_mode"] == "micro_knit_axis"
            results[label] = measure_principled_specular_coupon(tmp, mat, label, uv_radius=0.002, light_size=0.18)
    finally:
        settings.micro_knit_axis = old_axis
    assert all(math.isfinite(v) and v >= 0 for v in results.values()), results
    assert all(abs(v - results["base"]) > 1e-6 for k, v in results.items() if k != "base"), results
    return results


def check_specular_roughness_override(tmp, abi, loaded_lib) -> list[dict]:
    """Load recipes through the add-on; inspect the connected input and render a real coupon."""
    authored = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.rebuild_material = True
    source = tmp / "roughness.rsk.json"
    measurements = []
    unchanged = None
    for value in (0.2, 0.5, 0.8):
        authored["textile"]["specular_roughness_override"] = value
        source.write_text(json.dumps(authored), encoding="utf-8")
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(source))
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        obj = settings.generated_bundled_object
        mat = obj.data.materials[0]
        with abi.generate_static_assets(loaded_lib, obj.reachin_stockings.recipe_json) as handle:
            parameters = handle.material()
            scalar = parameters.pop("specular_roughness")
            assert math.isclose(scalar, value, abs_tol=1e-6), (scalar, value)
            if unchanged is None:
                unchanged = parameters
            else:
                assert parameters == unchanged, "Changed a non-roughness material parameter"
        bsdf = next(node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED")
        roughness_link, = bsdf.inputs["Roughness"].links
        assert roughness_link.from_socket.name == "Green"
        assert roughness_link.from_node.type == "SEPARATE_COLOR"
        texture_link, = roughness_link.from_node.inputs[0].links
        orm = material_image(mat, "ORM")
        assert texture_link.from_node.image == orm and orm.colorspace_settings.name == "Non-Color"
        assert orm.packed_file is not None
        pix = ((TEX_RES - 1 - CALF_PX[1]) * TEX_RES + CALF_PX[0]) * 4 + 1
        measurements.append({
            "authored": value,
            "compiled": scalar,
            "calf_orm_green": float(orm.pixels[pix]),
            "cycles_linear_luma": measure_principled_specular_coupon(tmp, mat, f"roughness_{value}"),
        })
    a, b, c = measurements
    assert a["calf_orm_green"] < b["calf_orm_green"] < c["calf_orm_green"], measurements
    assert all(math.isfinite(m["cycles_linear_luma"]) and m["cycles_linear_luma"] >= 0.0
               for m in measurements), measurements
    assert abs(a["cycles_linear_luma"] - c["cycles_linear_luma"]) > 1e-4, measurements
    return measurements


def check_specular_weight_override(tmp, abi, loaded_lib) -> list[dict]:
    authored = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
    authored["textile"]["coat_weight_override"] = 0.0
    authored["textile"]["sheen"] = 0.0
    authored["textile"]["specular_roughness_override"] = 0.35
    authored["textile"]["base_color"] = [0.0, 0.0, 0.0]
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.rebuild_material = True
    source = tmp / "specular_weight.rsk.json"
    controls = None
    measurements = []
    for weight in (0.0, 0.5, 1.0):
        authored["textile"]["specular_weight_override"] = weight
        source.write_text(json.dumps(authored), encoding="utf-8")
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(source))
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        obj = settings.generated_bundled_object
        mat = obj.data.materials[0]
        caps = json.loads(mat["reachin_optics_capabilities"])
        assert caps["specular_weight_mode"] == "principled_ior_level_half_weight"
        with abi.generate_static_assets(loaded_lib, obj.reachin_stockings.recipe_json) as handle:
            ir = handle.material()
            assert ir.pop("specular_weight") == weight
            if controls is None:
                controls = ir
            else:
                assert ir == controls
        bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        level = bsdf.inputs["Specular IOR Level"].default_value
        assert math.isclose(level, weight * 0.5, abs_tol=1e-6)
        assert bsdf.inputs["Coat Weight"].default_value == 0.0
        assert bsdf.inputs["Sheen Weight"].default_value == 0.0
        measured = measure_principled_specular_coupon(tmp, mat, f"specular_weight_{weight}")
        measurements.append({"weight": weight, "ior_level": float(level), "cycles_linear_luma": measured})
    zero, half, full = [x["cycles_linear_luma"] for x in measurements]
    assert all(math.isfinite(x) and x >= 0.0 for x in (zero, half, full)), measurements
    assert zero < half < full, measurements
    assert full - zero > 0.001, measurements
    return measurements


def check_coat_roughness_override(tmp, abi, loaded_lib) -> list[dict]:
    authored = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
    authored["textile"]["coat_weight_override"] = 0.7
    authored["textile"]["specular_weight_override"] = 0.0
    authored["textile"]["sheen"] = 0.0
    authored["textile"]["specular_roughness_override"] = 0.35
    authored["textile"]["base_color"] = [0.0, 0.0, 0.0]
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.rebuild_material = True
    source = tmp / "coat_roughness.rsk.json"
    controls = None
    measurements = []
    for roughness in (0.2, 0.5, 0.8):
        authored["textile"]["coat_roughness_override"] = roughness
        source.write_text(json.dumps(authored), encoding="utf-8")
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(source))
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        obj = settings.generated_bundled_object
        mat = obj.data.materials[0]
        caps = json.loads(mat["reachin_optics_capabilities"])
        assert caps["coat_roughness_mode"] == "principled_coat_roughness"
        with abi.generate_static_assets(loaded_lib, obj.reachin_stockings.recipe_json) as handle:
            ir = handle.material()
            assert math.isclose(ir.pop("coat_roughness"), roughness, abs_tol=1e-6)
            if controls is None:
                controls = ir
            else:
                assert ir == controls
        bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        value = bsdf.inputs["Coat Roughness"].default_value
        assert math.isclose(value, roughness, abs_tol=1e-6)
        assert math.isclose(bsdf.inputs["Coat Weight"].default_value, 0.7, abs_tol=1e-6)
        assert bsdf.inputs["Specular IOR Level"].default_value == 0.0
        assert bsdf.inputs["Sheen Weight"].default_value == 0.0
        measured = measure_principled_specular_coupon(tmp, mat, f"coat_roughness_{roughness}")
        measurements.append({"authored": roughness, "coat_roughness": float(value), "cycles_linear_luma": measured})
    low, mid, high = [x["cycles_linear_luma"] for x in measurements]
    assert all(math.isfinite(x) and x >= 0.0 for x in (low, mid, high)), measurements
    assert low > mid > high and low - high > 0.001, measurements
    return measurements


def check_micro_normal_reference(recipe_module) -> None:
    """Frozen numeric controls for the core's effective span and f64 rounding.

    Frequency is stored in f32 by Reference::from_recipe, including after the
    axial division. These controls must not use the plugin implementation to
    calculate their expected values.
    """
    base = copy.deepcopy(recipe_module.DEFAULT_RECIPE)
    cases = [
        ({}, {}, (96.0, 272.7272542317708, 1.0)),
        ({"open_toe": True}, {}, (96.0, 302.52099609375, 1.0)),
        ({"s_start": 0.8, "s_end": 0.2}, {}, (96.0, 2250.00048828125, 1.0)),
        ({"s_start": 0.23, "s_end": 0.78}, {}, (96.0, 327.2727457682292, 1.0)),
        ({}, {"relaxed_circumference_mm": 241.25, "relaxed_length_mm": 600.25,
              "courses_per_cm": 20.0}, (97.0, 151.64140828450522, 1.0)),
    ]
    for silhouette, industrial, expected in cases:
        candidate = copy.deepcopy(base)
        candidate["silhouette"].update(silhouette)
        candidate["industrial"].update(industrial)
        got = recipe_module.compute_micro_normal_scale(candidate, 512)
        assert all(math.isclose(a, b, rel_tol=1e-7) for a, b in zip(got, expected)), (got, expected)
    base.pop("industrial")
    assert recipe_module.compute_micro_normal_scale(base, 512) == cases[0][2]
    assert recipe_module.compute_micro_normal_scale(base, 512, has_reference=False) == (6.0, 6.0, 1.0)


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)

    # This must use the actual shared library embedded in the installed ZIP.
    os.environ.pop("REACHIN_FFI_LIB", None)
    lib_path = args.lib.resolve()
    out_dir = args.out.resolve()
    if out_dir.exists():
        raise FileExistsError(f"Output directory already exists: {out_dir}")

    builder = runpy.run_path(str(Path(__file__).resolve().parent / "build_zip.py"))
    with tempfile.TemporaryDirectory() as tmpdir:
        tmp = Path(tmpdir)
        zip_path = builder["build_zip"](tmp / "reachin_stockings.zip", lib_path)
        assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(zip_path), overwrite=True)
        bpy.ops.wm.read_factory_settings(use_empty=True)
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""

        from reachin_stockings import abi, materials, recipe

        check_micro_normal_reference(recipe)

        loaded_lib, used_path, lib_info = abi.load_library()
        plat, lib_name = abi.platform_lib_subpath()
        packaged = Path(abi.__file__).resolve().parent / "lib" / plat / lib_name
        assert used_path.resolve() == packaged

        # Scene setup with user-owned lights, skin material, and backdrop
        scene = bpy.context.scene
        setup_cycles(scene, 256, 384, samples=16, raw=False)
        cam = make_camera("RenderCam", (0.28, -1.65, 0.50), (0.0, 0.0, 0.40), lens=55.0)
        scene.camera = cam
        l_light = make_strip_light("UserStripLightL", (-0.9, -1.1, 0.75), (0.0, 0.0, 0.45), 140.0)
        r_light = make_strip_light("UserStripLightR", (1.1, -0.7, 0.70), (0.0, 0.0, 0.45), 95.0)
        l_energy_before = float(l_light.data.energy)
        r_energy_before = float(r_light.data.energy)

        body = load_obj_z_up(BUNDLED_OBJ, "UserMannequin")
        skin_mat = bpy.data.materials.new("UserSkinMat")
        skin_bsdf = shader_tree(skin_mat).nodes.get("Principled BSDF")
        skin_bsdf.inputs["Base Color"].default_value = (0.76, 0.54, 0.42, 1.0)
        skin_bsdf.inputs["Roughness"].default_value = 0.58
        body.data.materials.append(skin_mat)

        # A same-name user group must not be cleared by the plugin.
        user_group = bpy.data.node_groups.new(materials.LAYERED_NORMALS_GROUP_NAME, "ShaderNodeTree")
        user_group.use_fake_user = True
        user_group.nodes.new("ShaderNodeValue").label = "KEEP user group"

        # Generate low-gloss black sheer stocking on bundled #60 mannequin directly from ABI
        # (no Studio, no GLB), while keeping UserMannequin's skin material & user lights untouched.
        settings = scene.reachin_stockings
        settings.body_mode = "BUNDLED_MANNEQUIN"
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(FIXTURE_RECIPE))
        settings.use_exact_recipe_json = False
        settings.oiliness = 0.08
        settings.sheen = 0.45
        settings.rebuild_material = True
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()

        stock_obj = settings.generated_bundled_object
        mat = stock_obj.data.materials[0]
        assert mat is not None and mat.get("reachin_managed")
        assert l_light.data.energy == l_energy_before and r_light.data.energy == r_energy_before
        assert body.data.materials[0] == skin_mat

        caps_low = json.loads(mat["reachin_optics_capabilities"])
        assert caps_low["optics_mode"] == "optics_v1"
        assert caps_low["tangent_mode"] == "uv_tangent_anisotropic"
        assert caps_low["normal_mode"] == "layered_macro_micro"
        assert abs(caps_low["micro_normal_scale"][0] - 96.0) < 1e-4

        # Verify Blender's actual UV-reconstructed tangents, not just the ABI
        # attributes stored on the mesh. The frozen bundled fixture preserves
        # source corner order and uses a proper rotation into Blender space.
        frozen = json.loads((FIXTURE_RECIPE.parent / "expected.json").read_text(encoding="utf-8"))
        mesh = stock_obj.data
        mesh.calc_tangents(uvmap="UVMap")
        direction = mesh.attributes["reachin_tangent"]
        sign = mesh.attributes["reachin_tangent_sign"]
        tangent_checks = []
        for sample in frozen["samples"]:
            loop = mesh.loops[sample["corner"]]
            point = loop.vertex_index
            cosine = loop.tangent.dot(direction.data[point].vector)
            native_sign = float(loop.bitangent_sign)
            core_sign = float(sign.data[point].value)
            assert cosine >= 0.99 and native_sign == core_sign, (sample["corner"], cosine, native_sign, core_sign)
            tangent_checks.append({"corner": sample["corner"], "cosine": cosine, "sign": native_sign})
        mesh.free_tangents()
        native_bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        tangent_node = native_bsdf.inputs["Tangent"].links[0].from_node
        assert tangent_node.type == "TANGENT" and tangent_node.uv_map == "UVMap"

        # Verify packed image colorspaces & exact OpticsV1 calf pixel (223, 405)
        assert user_group.nodes[0].label == "KEEP user group"
        optics_img = material_image(mat, "OpticsV1")
        base_img = material_image(mat, "BaseColor")
        assert base_img.colorspace_settings.name == "sRGB"
        assert optics_img.colorspace_settings.name == "Non-Color"
        assert optics_img.packed_file is not None
        assert base_img.alpha_mode == "CHANNEL_PACKED"
        for label in ("ORM", "Normal", "MicroDetail_Normal"):
            assert material_image(mat, label).colorspace_settings.name == "Non-Color"

        px_y = TEX_RES - 1 - CALF_PX[1]
        px_i = (px_y * TEX_RES + CALF_PX[0]) * 4
        calf_u8 = [round(float(optics_img.pixels[px_i + c]) * 255.0) for c in range(3)]
        expected_calf = [121, 66, 0]
        for c in range(3):
            assert abs(calf_u8[c] - expected_calf[c]) <= 1, f"calf OpticsV1 {calf_u8} vs {expected_calf}"

        out_dir.mkdir(parents=True, exist_ok=True)
        low_png = out_dir / "01-black-low-gloss.png"
        scene.render.filepath = str(low_png)
        bpy.ops.render.render(write_still=True)
        low_spec_luma = measure_principled_specular_coupon(tmp, mat, "low_gloss")
        low_mat_name = mat.name
        low_displacement_mode = caps_low["displacement_mode"]
        with abi.generate_static_assets(
            loaded_lib, stock_obj.reachin_stockings.recipe_json
        ) as handle:
            low_roughness = handle.material()["specular_roughness"]

        # Measure Cycles Optics V1 linear transmittance vs #62 CPU reference
        calf_lin = tuple(v / 255.0 for v in calf_u8)
        fresnel_beta = float(caps_low["fresnel_beta"])
        occlusion_table = []
        for angle_deg in (0.0, 60.0, 75.0):
            ndotv = math.cos(math.radians(angle_deg))
            cpu_t = 1.0 - abi.eval_opacity_v1(loaded_lib, calf_lin, 0.0, ndotv, fresnel_beta)
            cyc_t = measure_optics_v1_transmittance(tmp, optics_img, fresnel_beta, angle_deg)
            err = abs(cyc_t - cpu_t)
            assert err <= 0.015, f"Optics V1 {angle_deg} deg: cycles={cyc_t:.4f} vs cpu={cpu_t:.4f}"
            occlusion_table.append(
                {
                    "angle_deg": angle_deg,
                    "ndotv": ndotv,
                    "cpu_transmittance": cpu_t,
                    "cycles_transmittance": cyc_t,
                    "abs_error": err,
                }
            )
        assert occlusion_table[0]["cycles_transmittance"] > occlusion_table[1]["cycles_transmittance"] > occlusion_table[2]["cycles_transmittance"]

        # Real Cycles negative control: malformed RGB must use the baked-alpha input.
        bad_img = bpy.data.images.new("InvalidOpticsPartition", 1, 1, alpha=True)
        bad_img.colorspace_settings.name = "Non-Color"
        bad_rgb = (230, 153, 204)
        bad_img.pixels.foreach_set([*(v / 255.0 for v in bad_rgb), 1.0])
        bad_img.pack()
        fallback_alpha = 0.42
        invalid_cpu = 1.0 - abi.eval_opacity_v1(
            loaded_lib, tuple(v / 255.0 for v in bad_rgb), fallback_alpha, 0.5, fresnel_beta
        )
        invalid_cycles = measure_optics_v1_transmittance(
            tmp, bad_img, fresnel_beta, 60.0, fallback_alpha
        )
        assert abs(invalid_cpu - 0.58) < 1e-6
        assert abs(invalid_cycles - invalid_cpu) <= 0.015
        bpy.data.images.remove(bad_img)

        # Rebuild with one changed recipe parameter: oiliness only.
        mat_count_before = len([m for m in bpy.data.materials if m.get("reachin_managed")])
        settings.oiliness = 0.85
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        mat = stock_obj.data.materials[0]
        assert mat.name != low_mat_name
        mat_count_after = len([m for m in bpy.data.materials if m.get("reachin_managed")])
        assert mat_count_after == mat_count_before == 1
        assert user_group.nodes[0].label == "KEEP user group"
        with abi.generate_static_assets(
            loaded_lib, stock_obj.reachin_stockings.recipe_json
        ) as handle:
            high_roughness = handle.material()["specular_roughness"]
        assert high_roughness < low_roughness
        high_png = out_dir / "02-black-high-gloss.png"
        scene.render.filepath = str(high_png)
        bpy.ops.render.render(write_still=True)
        high_spec_luma = measure_principled_specular_coupon(tmp, mat, "high_gloss")
        assert high_spec_luma > low_spec_luma, f"Expected high gloss ({high_spec_luma}) > low gloss ({low_spec_luma})"

        # #62 CPU filament reference comparison at -30 / +30 deg
        view_tbn = (-0.5, 0.0, math.sqrt(0.75))
        light_tbn = (0.5, 0.0, math.sqrt(0.75))
        cpu_low = abi.sample_filament_from_v1(
            loaded_lib, tuple(calf_u8), 1.54, low_roughness, 0.048, 0.0, view_tbn, light_tbn
        )
        cpu_high = abi.sample_filament_from_v1(
            loaded_lib, tuple(calf_u8), 1.54, high_roughness, 0.048, 0.0, view_tbn, light_tbn
        )
        assert cpu_low and cpu_high and cpu_high["directional"] > cpu_low["directional"]

        # Save & reopen .blend check
        mat_name = mat.name
        blend_path = tmp / "optics_cycles.blend"
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(blend_path))
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(blend_path))
        reopened_mat = bpy.data.materials[mat_name]
        reopened_opt = material_image(reopened_mat, "OpticsV1")
        assert reopened_opt.packed_file is not None
        assert reopened_opt.colorspace_settings.name == "Non-Color"
        bsdf_re = next(n for n in reopened_mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        assert bsdf_re.inputs["Alpha"].is_linked
        assert bsdf_re.inputs["Normal"].is_linked

        # Missing-channel degradation checks
        reopened_stock = bpy.data.objects["ReachinStocking_Bundled"]
        # Turning rebuild off preserves the actual material and its node edits.
        reopened_settings = bpy.context.scene.reachin_stockings
        reopened_settings.rebuild_material = False
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert reopened_stock.data.materials[0] == reopened_mat

        # Exercise material capability fallbacks on a separate unlinked object.
        fallback_mesh = bpy.data.meshes.new("FallbackMesh")
        fallback_test_obj = bpy.data.objects.new("FallbackTest", fallback_mesh)
        dummy_mat = {"base_color": [0.05, 0.05, 0.06], "specular_roughness_anisotropy": 0.65, "specular_ior": 1.54}
        _, deg_no_tan = materials.build_or_update_stocking_material(
            fallback_test_obj, dummy_mat, {"texture_resolution": 512}, textures={}, has_tangents=False
        )
        assert deg_no_tan["optics_mode"] == "scalar_opacity_fallback"
        assert deg_no_tan["tangent_mode"] == "isotropic_fallback_no_tangents"
        assert deg_no_tan["normal_mode"] == "mesh_normals_only"
        assert deg_no_tan["displacement_mode"] == "none"
        fallback_mat = fallback_test_obj.data.materials[0]
        bpy.data.objects.remove(fallback_test_obj)
        bpy.data.meshes.remove(fallback_mesh)
        materials.discard_unused_material(fallback_mat)

        # Static alpha fallback check when optics_v1 is disabled
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""
        bpy.context.scene.reachin_stockings.body_mode = "BUNDLED_MANNEQUIN"
        bpy.context.scene.reachin_stockings.optics_v1 = False
        bpy.context.scene.reachin_stockings.rebuild_material = True
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        fallback_caps = json.loads(reopened_stock.data.materials[0]["reachin_optics_capabilities"])
        assert fallback_caps["optics_mode"] == "static_alpha_fallback"

        roughness_override_checks = check_specular_roughness_override(tmp, abi, loaded_lib)
        specular_weight_checks = check_specular_weight_override(tmp, abi, loaded_lib)
        coat_roughness_checks = check_coat_roughness_override(tmp, abi, loaded_lib)

        report = {
            "schema": "reachin.blender-cycles-optics.v1",
            "blender_version": bpy.app.version_string,
            "core_abi": lib_info,
            "render_settings": {"engine": "CYCLES", "device": "CPU", "samples": 16, "resolution": [256, 384]},
            "calf_pixel": list(CALF_PX),
            "calf_optics_v1_rgb8": calf_u8,
            "micro_normal_scale": caps_low["micro_normal_scale"],
            "native_tangent_checks": tangent_checks,
            "occlusion_vs_cpu": occlusion_table,
            "principled_film_alpha": check_film_alpha(tmp, materials),
            "invalid_optics_partition": {"cpu": invalid_cpu, "cycles": invalid_cycles},
            "displacement_mode": low_displacement_mode,
            "gloss_response": {
                "low_gloss_cycles_linear_luma": low_spec_luma,
                "high_gloss_cycles_linear_luma": high_spec_luma,
                "high_over_low_ratio": high_spec_luma / max(low_spec_luma, 1e-8),
                "low_roughness": low_roughness,
                "high_roughness": high_roughness,
                "cpu_filament_low": cpu_low,
                "cpu_filament_high": cpu_high,
                "note": "Cycles uses Principled BSDF (GGX/Aniso) rather than the cylindrical filament_lobe; absolute reflectance scale differs while monotonic gloss trend matches.",
            },
            "specular_roughness_override": roughness_override_checks,
            "specular_weight_override": specular_weight_checks,
            "coat_roughness_override": coat_roughness_checks,
            "highlight_coupon_linear_luma": check_highlight_controls(tmp),
            "degradation_checks": {
                "no_tangents_no_textures": deg_no_tan,
                "optics_v1_disabled": fallback_caps["optics_mode"],
            },
            "unsupported_or_approximated": caps_low["unsupported_or_approximated"],
        }
        (out_dir / "cycles_optics_report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    print(
        f"BLENDER_CYCLES_OPTICS_PASS blender={bpy.app.version_string} "
        f"calf_rgb8={calf_u8} low_spec={low_spec_luma:.5f} high_spec={high_spec_luma:.5f} "
        f"T0={occlusion_table[0]['cycles_transmittance']:.4f} "
        f"T60={occlusion_table[1]['cycles_transmittance']:.4f} "
        f"T75={occlusion_table[2]['cycles_transmittance']:.4f}"
    )


if __name__ == "__main__":
    main()
