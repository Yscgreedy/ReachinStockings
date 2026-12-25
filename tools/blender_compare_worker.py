"""Background Blender worker for Issue #67 layered comparison.

Compares two Blender columns on the same fixed scene, camera, mannequin, and lights:
  1. Legacy GLB import (`<pkg>/import_blender.py`)
  2. Native Blender plugin (`reachin_stockings` via shared `libreachin_ffi`)

Must be invoked with an isolated `BLENDER_USER_RESOURCES` directory:
  BLENDER_USER_RESOURCES="$TMP" blender --background --factory-startup --python-exit-code 1 \
    --python tools/blender_compare_worker.py -- \
    --recipe <path.rsk.json> \
    --pkg <legacy_export_dir> \
    --lib <libreachin_ffi> \
    --scene validation/comparison-v1/scene.json \
    --out <sample_blender_dir> \
    --sample-id <id> \
    [--samples 24] [--is-baseline] [--fault-srgb-optics]
"""

from __future__ import annotations

import argparse
import json
import math
import runpy
import struct
import sys
import tempfile
import zlib
from pathlib import Path
from typing import Any

import bpy
from mathutils import Matrix, Vector

REPO_ROOT = Path(__file__).resolve().parents[1]
AXIS_Y_UP_TO_Z_UP = Matrix.Rotation(math.pi / 2.0, 4, "X")
AXIS_Z_UP_TO_Y_UP = AXIS_Y_UP_TO_Z_UP.inverted()


def srgb_to_linear(c: float) -> float:
    c = max(0.0, min(1.0, float(c)))
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def y_up_to_z_up(vec: tuple[float, float, float] | list[float]) -> Vector:
    return AXIS_Y_UP_TO_Z_UP @ Vector((float(vec[0]), float(vec[1]), float(vec[2])))


def z_up_to_y_up(vec: Vector) -> list[float]:
    v = AXIS_Z_UP_TO_Y_UP @ vec
    return [float(v.x), float(v.y), float(v.z)]


def load_normalized_body_obj(path: Path, name: str, skin_color_srgb: list[float]) -> bpy.types.Object:
    """Load bundled CC0 OBJ normalized identically to tools/test_blender_import_fit.py."""
    vertices: list[tuple[float, float, float]] = []
    faces: list[tuple[int, ...]] = []
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "v":
            vertices.append((float(parts[1]), float(parts[2]), float(parts[3])))
        elif parts[0] == "f":
            faces.append(tuple(int(part.split("/")[0]) - 1 for part in parts[1:]))
    xs = [v[0] for v in vertices]
    ys = [v[1] for v in vertices]
    x_center = (max(xs) + min(xs)) * 0.5
    floor_y = min(ys)
    verts_z_up = [(x - x_center, -z, y - floor_y) for x, y, z in vertices]

    mesh = bpy.data.meshes.new(f"{name}_Mesh")
    mesh.from_pydata(verts_z_up, [], faces)
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)

    mat = bpy.data.materials.new("ReachinCompareSkinMat")
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        r, g, b = (srgb_to_linear(c) for c in skin_color_srgb)
        bsdf.inputs["Base Color"].default_value = (r, g, b, 1.0)
        bsdf.inputs["Roughness"].default_value = 0.58
    obj.data.materials.append(mat)
    return obj


def camera_eye_from_orbit(cam_cfg: dict[str, Any]) -> list[float]:
    tx, ty, tz = (float(v) for v in cam_cfg["target_m"])
    yaw = float(cam_cfg["yaw_rad"])
    pitch = float(cam_cfg["pitch_rad"])
    dist = float(cam_cfg["distance_m"])
    cp = math.cos(pitch)
    return [
        tx + dist * cp * math.sin(yaw),
        ty + dist * math.sin(pitch),
        tz + dist * cp * math.cos(yaw),
    ]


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


def setup_matched_camera(scene: bpy.types.Scene, cam_cfg: dict[str, Any]) -> bpy.types.Object:
    eye_y_up = camera_eye_from_orbit(cam_cfg)
    target_y_up = cam_cfg["target_m"]
    cam_data = bpy.data.cameras.new(cam_cfg.get("name", "ReachinDisplayCamera"))
    cam_data.sensor_fit = "VERTICAL"
    cam_data.angle_y = math.radians(float(cam_cfg["vertical_fov_deg"]))
    cam_data.clip_start = float(cam_cfg["near_m"])
    cam_data.clip_end = float(cam_cfg["far_m"])
    cam_obj = bpy.data.objects.new(cam_data.name, cam_data)
    scene.collection.objects.link(cam_obj)
    cam_obj.location = y_up_to_z_up(eye_y_up)
    direction = y_up_to_z_up(target_y_up) - cam_obj.location
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam_obj
    return cam_obj


def add_directional_area_light(
    scene: bpy.types.Scene,
    name: str,
    dir_y_up: list[float],
    target_y_up: list[float],
    color: list[float],
    energy: float,
    size_x: float,
    size_y: float,
    distance: float = 2.2,
) -> bpy.types.Object:
    d_z = y_up_to_z_up(dir_y_up).normalized()
    target_z = y_up_to_z_up(target_y_up)
    ld = bpy.data.lights.new(name, type="AREA")
    ld.shape = "RECTANGLE"
    ld.size = size_x
    ld.size_y = size_y
    ld.color = (float(color[0]), float(color[1]), float(color[2]))
    ld.energy = float(energy)
    lo = bpy.data.objects.new(name, ld)
    lo.location = target_z + d_z * distance
    lo.rotation_euler = (target_z - lo.location).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(lo)
    return lo


def setup_matched_lighting_and_world(scene: bpy.types.Scene, scene_cfg: dict[str, Any]) -> None:
    light_cfg = scene_cfg["lighting"]
    st = light_cfg["studio_lights_y_up"]
    cy = light_cfg["cycles_matched_lights"]
    target_y = [0.0, 0.45, 0.0]
    strip_w, strip_h = (float(v) for v in cy["strip_size_m"])

    world = bpy.data.worlds.new("ReachinCompareWorld")
    scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg is not None:
        wc = cy["world_color_linear"]
        bg.inputs["Color"].default_value = (float(wc[0]), float(wc[1]), float(wc[2]), 1.0)
        bg.inputs["Strength"].default_value = float(cy["world_strength"])

    add_directional_area_light(
        scene, "CompareKey", st["key"]["dir"], target_y, st["key"]["color"], cy["key_energy_w"], 0.9, 0.9, 2.4
    )
    add_directional_area_light(
        scene, "CompareFill", st["fill"]["dir"], target_y, st["fill"]["color"], cy["fill_energy_w"], 1.2, 1.2, 2.4
    )
    add_directional_area_light(
        scene, "CompareRim", st["rim"]["dir"], target_y, st["rim"]["color"], cy["rim_energy_w"], 0.8, 1.4, 2.2
    )
    add_directional_area_light(
        scene, "CompareStripL", st["strip_left"]["dir"], target_y, st["strip_left"]["color"], cy["strip_left_energy_w"], strip_w, strip_h, 1.9
    )
    add_directional_area_light(
        scene, "CompareStripR", st["strip_right"]["dir"], target_y, st["strip_right"]["color"], cy["strip_right_energy_w"], strip_w, strip_h, 1.9
    )


def find_stocking_object() -> bpy.types.Object:
    candidates = [
        obj for obj in bpy.context.scene.objects if obj.type == "MESH" and obj.material_slots
    ]
    if len(candidates) != 1:
        raise RuntimeError(f"Expected exactly 1 stocking mesh, found {len(candidates)}: {[c.name for c in candidates]}")
    return candidates[0]


def find_optics_v1_image_and_params(mat: bpy.types.Material) -> tuple[bpy.types.Image | None, float, float]:
    """Find the OpticsV1 ShaderNodeTexImage and Fresnel params inside a material or its node group."""
    for node in mat.node_tree.nodes:
        if node.type == "GROUP" and node.node_tree is not None and "Optics V1" in node.node_tree.name:
            img = None
            beta = 0.45
            min_cos = 0.09
            has_beta_input = False
            has_min_cos_input = False
            for inp in node.inputs:
                if inp.name == "Fresnel Beta":
                    beta = float(inp.default_value)
                    has_beta_input = True
                elif inp.name == "Min Cosine":
                    min_cos = float(inp.default_value)
                    has_min_cos_input = True
            for gn in node.node_tree.nodes:
                if gn.type == "TEX_IMAGE" and gn.image is not None:
                    img = gn.image
                elif (
                    not has_beta_input
                    and gn.type == "MATH"
                    and gn.operation == "POWER"
                    and "path" in gn.label.lower()
                    and not gn.inputs[1].is_linked
                ):
                    try:
                        val = float(gn.inputs[1].default_value)
                        if val < 0.0:
                            beta = -val
                    except Exception:
                        pass
                elif (
                    not has_min_cos_input
                    and gn.type == "MATH"
                    and gn.operation == "MAXIMUM"
                    and "grazing" in gn.label.lower()
                    and not gn.inputs[1].is_linked
                ):
                    try:
                        min_cos = float(gn.inputs[1].default_value)
                    except Exception:
                        pass
            return img, beta, min_cos
    return None, 0.45, 0.09


def extract_layer1_from_object(
    obj: bpy.types.Object,
    recipe: dict[str, Any],
    scene_cfg: dict[str, Any],
    package_dir: Path | None = None,
) -> dict[str, Any]:
    """Extract #60-compatible mesh + corner + image readback in core RH Y-up meters."""
    bpy.context.view_layer.update()
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    mesh = evaluated.to_mesh()
    try:
        mesh.calc_loop_triangles()
        mesh.calc_tangents()
        world_m = evaluated.matrix_world
        normal_m = world_m.to_3x3().inverted().transposed()
        uv_layer = mesh.uv_layers.active
        if uv_layer is None:
            raise RuntimeError(f"Stocking mesh '{obj.name}' has no UV layer")

        tri_indices: list[int] = []
        vertex_positions: list[list[float]] = []
        vertex_normals: list[list[float]] = []
        vertex_tangents: list[list[float]] = []
        vertex_uvs: list[list[float]] = []

        # Collect raw corner stream from evaluated loop triangles.
        # For glTF/Blender imported meshes we preserve exact evaluated loop vertices;
        # for native plugin readback we check vertex indices & CRC32 directly against #60.
        vert_map: dict[int, int] = {}
        for tri in mesh.loop_triangles:
            for loop_idx in tri.loops:
                loop = mesh.loops[loop_idx]
                vi = loop.vertex_index
                if vi not in vert_map:
                    vert_map[vi] = vi
                tri_indices.append(vi)

        # Build dense vertex arrays indexed by mesh.vertices index
        n_verts = len(mesh.vertices)
        pos_arr: list[list[float]] = [[0.0, 0.0, 0.0]] * n_verts
        nrm_arr: list[list[float]] = [[0.0, 1.0, 0.0]] * n_verts
        tan_arr: list[list[float]] = [[1.0, 0.0, 0.0, 1.0]] * n_verts
        uv_arr: list[list[float]] = [[0.0, 0.0]] * n_verts
        filled = [False] * n_verts

        for tri in mesh.loop_triangles:
            for loop_idx in tri.loops:
                loop = mesh.loops[loop_idx]
                vi = loop.vertex_index
                if filled[vi]:
                    continue
                filled[vi] = True
                wp = world_m @ mesh.vertices[vi].co
                wn = (normal_m @ loop.normal).normalized()
                wt = (world_m.to_3x3() @ loop.tangent).normalized()
                uv = uv_layer.data[loop_idx].uv
                pos_arr[vi] = z_up_to_y_up(wp)
                nrm_arr[vi] = z_up_to_y_up(wn)
                t_y = z_up_to_y_up(wt)
                tan_arr[vi] = [t_y[0], t_y[1], t_y[2], float(loop.bitangent_sign)]
                uv_arr[vi] = [float(uv.x), 1.0 - float(uv.y)]

        crc32_hex = f"{zlib.crc32(struct.pack(f'<{len(tri_indices)}I', *tri_indices)):08x}"

        mat = obj.data.materials[0] if obj.data.materials else None
        if mat is None:
            raise RuntimeError(f"Stocking mesh '{obj.name}' has no material")
        optics_img, fresnel_beta, min_cos = find_optics_v1_image_and_params(mat)
        base_img = bpy.data.images.get(f"{mat.name}_BaseColor")
        if base_img is None:
            # Find Base Color image linked to Principled BSDF for legacy GLB import
            bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
            if bsdf and bsdf.inputs["Base Color"].is_linked:
                src = bsdf.inputs["Base Color"].links[0].from_node
                if src.type == "TEX_IMAGE":
                    base_img = src.image

        opt_w, opt_h = tuple(optics_img.size) if optics_img else (0, 0)
        opt_buf: list[float] = []
        if optics_img is not None and opt_w > 0 and opt_h > 0:
            opt_buf = [0.0] * (opt_w * opt_h * 4)
            optics_img.pixels.foreach_get(opt_buf)

        base_w, base_h = tuple(base_img.size) if base_img else (0, 0)
        base_buf: list[float] = []
        if base_img is not None and base_w > 0 and base_h > 0:
            base_buf = [0.0] * (base_w * base_h * 4)
            base_img.pixels.foreach_get(base_buf)

        samples = []
        corners = scene_cfg["corner_indices"]
        for region in scene_cfg["leg_regions"]:
            neg_c, pos_c = corners[region]
            for side, corner_idx in (("negative_x", neg_c), ("positive_x", pos_c)):
                if corner_idx >= len(tri_indices):
                    raise RuntimeError(f"Corner index {corner_idx} out of range ({len(tri_indices)})")
                vi = tri_indices[corner_idx]
                uv = uv_arr[vi]
                px = int((uv[0] % 1.0) * opt_w) if opt_w else 0
                py_gltf = min(opt_h - 1, max(0, int(uv[1] * opt_h))) if opt_h else 0
                py_blender = (opt_h - 1 - py_gltf) if opt_h else 0
                optics_rgb8 = [0, 0, 0]
                if opt_buf:
                    pi = (py_blender * opt_w + px) * 4
                    optics_rgb8 = [
                        round(max(0.0, min(1.0, opt_buf[pi + c])) * 255.0) for c in range(3)
                    ]
                alpha8 = 0
                if base_buf and base_w == opt_w and base_h == opt_h:
                    pi = (py_blender * base_w + px) * 4
                    alpha8 = round(max(0.0, min(1.0, base_buf[pi + 3])) * 255.0)
                samples.append(
                    {
                        "region": region,
                        "side": side,
                        "corner": corner_idx,
                        "position_m": pos_arr[vi],
                        "normal": nrm_arr[vi],
                        "tangent": tan_arr[vi],
                        "uv": uv,
                        "pixel": [px, py_gltf],
                        "optics_rgb8": optics_rgb8,
                        "alpha8": alpha8,
                    }
                )

        # Material metadata
        material_meta: dict[str, Any] = {
            "fresnel_beta": fresnel_beta,
            "min_abs_ndotv": min_cos,
            "optics_colorspace": optics_img.colorspace_settings.name if optics_img else None,
            "base_colorspace": base_img.colorspace_settings.name if base_img else None,
            "base_alpha_mode": base_img.alpha_mode if base_img else None,
        }
        bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
        out_node = next((n for n in mat.node_tree.nodes if n.type == "OUTPUT_MATERIAL"), None)
        wiring = {
            "base_color_linked": bool(bsdf and bsdf.inputs["Base Color"].is_linked),
            "alpha_linked": bool(bsdf and bsdf.inputs["Alpha"].is_linked),
            "normal_linked": bool(bsdf and bsdf.inputs["Normal"].is_linked),
            "displacement_linked": bool(out_node and out_node.inputs["Displacement"].is_linked),
        }

        if package_dir is not None and (package_dir / "openpbr_material.json").is_file():
            pbr = json.loads((package_dir / "openpbr_material.json").read_text(encoding="utf-8"))
            material_meta["specular_ior"] = pbr.get("specular_ior")
            material_meta["specular_roughness"] = pbr.get("specular_roughness")
            material_meta["stocking_ext"] = pbr.get("stocking_ext", {})
        if "reachin_optics_capabilities" in mat:
            material_meta["capabilities"] = json.loads(mat["reachin_optics_capabilities"])

        return {
            "vertex_count": n_verts,
            "triangles": len(tri_indices) // 3,
            "index_crc32": crc32_hex,
            "resolution": opt_w,
            "material": material_meta,
            "wiring": wiring,
            "samples": samples,
            "denier": float(recipe["textile"]["denier"]),
            "oiliness": float(recipe["textile"]["oiliness"]),
            "sheen": float(recipe["textile"]["sheen"]),
        }
    finally:
        evaluated.to_mesh_clear()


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


def measure_optics_v1_transmittance_cycles(
    tmp: Path,
    optics_img: bpy.types.Image,
    fresnel_beta: float,
    min_cosine: float,
    calf_px: tuple[int, int],
    tex_res: int,
    angle_deg: float,
    tag: str,
) -> float:
    """Measure pure Cycles linear transmittance of the Reachin Optics V1 node group."""
    from reachin_stockings import materials

    scene = bpy.data.scenes.new(f"OpticsProbe_{tag}_{int(angle_deg)}")
    prev_scene = bpy.context.window.scene if bpy.context.window else bpy.context.scene
    if bpy.context.window:
        bpy.context.window.scene = scene
    setup_cycles(scene, 64, 64, samples=16, raw=True)

    world = bpy.data.worlds.new(f"ProbeWorld_{tag}_{int(angle_deg)}")
    scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Color"].default_value = (1.0, 1.0, 1.0, 1.0)
        bg.inputs["Strength"].default_value = 1.0

    u = (calf_px[0] + 0.5) / tex_res
    v_blender = 1.0 - (calf_px[1] + 0.5) / tex_res
    mesh = bpy.data.meshes.new(f"Coupon_{tag}_{int(angle_deg)}")
    mesh.from_pydata([(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    uv_layer.data.foreach_set("uv", [u, v_blender] * 4)
    mesh.update()
    plane = bpy.data.objects.new(f"Coupon_{tag}_{int(angle_deg)}", mesh)
    scene.collection.objects.link(plane)

    mat = bpy.data.materials.new(f"ProbeMat_{tag}_{int(angle_deg)}")
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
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
    og = materials._ensure_optics_v1_group(f"ProbeOptics_{tag}_{int(angle_deg)}", optics_img)
    og_n = nodes.new("ShaderNodeGroup")
    og_n.node_tree = og
    og_n.inputs["Fresnel Beta"].default_value = fresnel_beta
    og_n.inputs["Min Cosine"].default_value = min_cosine
    links.new(uv_n.outputs["UV"], og_n.inputs["UV"])
    links.new(og_n.outputs["Opacity"], mix_n.inputs["Fac"])
    links.new(trans_n.outputs["BSDF"], mix_n.inputs[1])
    links.new(black_n.outputs["Emission"], mix_n.inputs[2])
    links.new(mix_n.outputs["Shader"], out_n.inputs["Surface"])
    plane.data.materials.append(mat)

    rad = math.radians(angle_deg)
    cam_data = bpy.data.cameras.new(f"ProbeCam_{tag}_{int(angle_deg)}")
    cam_data.lens = 85.0
    cam = bpy.data.objects.new(cam_data.name, cam_data)
    cam.location = Vector((2.0 * math.sin(rad), 0.0, 2.0 * math.cos(rad)))
    cam.rotation_euler = (Vector((0.0, 0.0, 0.0)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(cam)
    scene.camera = cam

    exr_path = tmp / f"optics_v1_{tag}_{int(angle_deg)}.exr"
    scene.render.filepath = str(exr_path)
    with bpy.context.temp_override(scene=scene):
        bpy.ops.render.render(write_still=True)
    rgb = read_center_linear_rgb(exr_path)
    if bpy.context.window and prev_scene and prev_scene.name in bpy.data.scenes:
        bpy.context.window.scene = prev_scene
    bpy.data.scenes.remove(scene)
    return float(rgb[0])


def measure_principled_specular_coupon(
    tmp: Path,
    mat: bpy.types.Material,
    calf_px: tuple[int, int],
    tex_res: int,
    label: str,
) -> float:
    scene = bpy.data.scenes.new(f"SpecProbe_{label}")
    setup_cycles(scene, 64, 64, samples=16, raw=True)
    world = bpy.data.worlds.new(f"SpecWorld_{label}")
    scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Strength"].default_value = 0.0

    u = (calf_px[0] + 0.5) / tex_res
    v_blender = 1.0 - (calf_px[1] + 0.5) / tex_res
    mesh = bpy.data.meshes.new(f"SpecCoupon_{label}")
    mesh.from_pydata([(-0.5, -0.5, 0), (0.5, -0.5, 0), (0.5, 0.5, 0), (-0.5, 0.5, 0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    uv_layer.data.foreach_set("uv", [u, v_blender] * 4)
    mesh.update()
    plane = bpy.data.objects.new(f"SpecCoupon_{label}", mesh)
    plane.data.materials.append(mat)
    scene.collection.objects.link(plane)

    cam_rad = math.radians(-30.0)
    light_rad = math.radians(30.0)
    cam_data = bpy.data.cameras.new(f"SpecCam_{label}")
    cam_data.lens = 85.0
    cam = bpy.data.objects.new(cam_data.name, cam_data)
    cam.location = Vector((1.5 * math.sin(cam_rad), 0.0, 1.5 * math.cos(cam_rad)))
    cam.rotation_euler = (Vector((0.0, 0.0, 0.0)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(cam)
    scene.camera = cam

    ld = bpy.data.lights.new(f"SpecLight_{label}", type="AREA")
    ld.size = 0.5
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
    bpy.data.scenes.remove(scene)
    return float(0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2])


def render_bare_and_stocking(
    scene_cfg: dict[str, Any],
    recipe: dict[str, Any],
    stocking_obj: bpy.types.Object,
    samples: int,
    bare_path: Path,
    stocking_path: Path,
) -> None:
    scene = bpy.context.scene
    cam_cfg = scene_cfg["camera"]
    setup_cycles(scene, int(cam_cfg["width"]), int(cam_cfg["height"]), samples=samples, raw=False)
    setup_matched_camera(scene, cam_cfg)
    setup_matched_lighting_and_world(scene, scene_cfg)
    body_path = REPO_ROOT / scene_cfg["body"]["obj_path"]
    load_normalized_body_obj(body_path, "ReachinCompareBody", recipe["textile"]["skin_color"])

    stocking_obj.hide_render = True
    scene.render.filepath = str(bare_path)
    bpy.ops.render.render(write_still=True)

    stocking_obj.hide_render = False
    scene.render.filepath = str(stocking_path)
    bpy.ops.render.render(write_still=True)


def run_column_legacy(
    pkg_dir: Path,
    recipe: dict[str, Any],
    scene_cfg: dict[str, Any],
    out_dir: Path,
    tmp: Path,
    samples: int,
) -> dict[str, Any]:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    runpy.run_path(str(pkg_dir / "import_blender.py"), run_name="__main__")
    stocking_obj = find_stocking_object()
    layer1 = extract_layer1_from_object(stocking_obj, recipe, scene_cfg, package_dir=pkg_dir)

    mat = stocking_obj.data.materials[0]
    optics_img, fresnel_beta, min_cos = find_optics_v1_image_and_params(mat)
    calf_sample = next(s for s in layer1["samples"] if s["region"] == "calf" and s["side"] == "negative_x")
    calf_px = (int(calf_sample["pixel"][0]), int(calf_sample["pixel"][1]))
    tex_res = int(layer1["resolution"] or 512)

    transmittance = {}
    if optics_img is not None:
        for deg in (0.0, 60.0, 75.0):
            transmittance[f"{int(deg)}"] = measure_optics_v1_transmittance_cycles(
                tmp, optics_img, fresnel_beta, min_cos, calf_px, tex_res, deg, "legacy"
            )
    spec_luma = measure_principled_specular_coupon(tmp, mat, calf_px, tex_res, "legacy")

    bare_png = out_dir / "legacy_bare.png"
    stocking_png = out_dir / "legacy_stocking.png"
    render_bare_and_stocking(scene_cfg, recipe, stocking_obj, samples, bare_png, stocking_png)

    return {
        "column": "legacy_glb",
        "layer1": layer1,
        "layer2": {
            "transmittance_by_angle_deg": transmittance,
            "specular_coupon_linear_luma": spec_luma,
            "fresnel_beta": fresnel_beta,
            "min_cosine": min_cos,
            "calf_pixel": list(calf_px),
            "optics_colorspace": optics_img.colorspace_settings.name if optics_img else None,
        },
        "layer3": {
            "bare_png": str(bare_png.name),
            "stocking_png": str(stocking_png.name),
            "view_transform": "AgX",
            "exposure": 0.0,
            "samples": samples,
            "resolution": [int(scene_cfg["camera"]["width"]), int(scene_cfg["camera"]["height"])],
        },
    }


def run_column_native(
    recipe_path: Path,
    recipe: dict[str, Any],
    lib_path: Path,
    scene_cfg: dict[str, Any],
    out_dir: Path,
    tmp: Path,
    samples: int,
    fault_srgb_optics: bool = False,
) -> dict[str, Any]:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
    bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = str(lib_path)

    from reachin_stockings import abi

    _, _, lib_info = abi.load_library(str(lib_path))

    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(recipe_path))
    settings.use_exact_recipe_json = True
    settings.rebuild_material = True
    assert "FINISHED" in bpy.ops.reachin.generate_stocking()

    stocking_obj = settings.generated_bundled_object
    assert stocking_obj is not None
    layer1 = extract_layer1_from_object(stocking_obj, recipe, scene_cfg, package_dir=None)

    mat = stocking_obj.data.materials[0]
    optics_img, fresnel_beta, min_cos = find_optics_v1_image_and_params(mat)
    assert optics_img is not None, "Native plugin must attach OpticsV1 image"
    if fault_srgb_optics:
        # Deliberate fault injection: misinterpret linear OpticsV1 as sRGB!
        optics_img.colorspace_settings.name = "sRGB"

    calf_sample = next(s for s in layer1["samples"] if s["region"] == "calf" and s["side"] == "negative_x")
    calf_px = (int(calf_sample["pixel"][0]), int(calf_sample["pixel"][1]))
    tex_res = int(layer1["resolution"] or 512)

    transmittance = {}
    for deg in (0.0, 60.0, 75.0):
        transmittance[f"{int(deg)}"] = measure_optics_v1_transmittance_cycles(
            tmp, optics_img, fresnel_beta, min_cos, calf_px, tex_res, deg, "native"
        )
    spec_luma = measure_principled_specular_coupon(tmp, mat, calf_px, tex_res, "native")

    bare_png = out_dir / "native_bare.png"
    stocking_png = out_dir / "native_stocking.png"
    if not fault_srgb_optics:
        render_bare_and_stocking(scene_cfg, recipe, stocking_obj, samples, bare_png, stocking_png)

    return {
        "column": "native_plugin",
        "core_abi": lib_info,
        "fault_srgb_optics": fault_srgb_optics,
        "layer1": layer1,
        "layer2": {
            "transmittance_by_angle_deg": transmittance,
            "specular_coupon_linear_luma": spec_luma,
            "fresnel_beta": fresnel_beta,
            "min_cosine": min_cos,
            "calf_pixel": list(calf_px),
            "optics_colorspace": optics_img.colorspace_settings.name,
        },
        "layer3": {
            "bare_png": str(bare_png.name) if not fault_srgb_optics else None,
            "stocking_png": str(stocking_png.name) if not fault_srgb_optics else None,
            "view_transform": "AgX",
            "exposure": 0.0,
            "samples": samples,
            "resolution": [int(scene_cfg["camera"]["width"]), int(scene_cfg["camera"]["height"])],
        },
    }


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--recipe", type=Path, required=True)
    parser.add_argument("--pkg", type=Path, required=True)
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--scene", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--sample-id", required=True)
    parser.add_argument("--samples", type=int, default=24)
    parser.add_argument("--is-baseline", action="store_true")
    parser.add_argument("--fault-srgb-optics", action="store_true")
    args = parser.parse_args(argv)

    recipe_path = args.recipe.resolve()
    pkg_dir = args.pkg.resolve()
    lib_path = args.lib.resolve()
    scene_cfg = json.loads(args.scene.resolve().read_text(encoding="utf-8"))
    recipe = json.loads(recipe_path.read_text(encoding="utf-8"))
    out_dir = args.out.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    builder = runpy.run_path(str(REPO_ROOT / "plugins" / "blender" / "build_zip.py"))
    with tempfile.TemporaryDirectory() as tmpdir:
        tmp = Path(tmpdir)
        zip_path = builder["build_zip"](tmp / "reachin_stockings.zip", lib_path)
        assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(zip_path), overwrite=True)

        if args.fault_srgb_optics:
            native = run_column_native(
                recipe_path, recipe, lib_path, scene_cfg, out_dir, tmp, args.samples, fault_srgb_optics=True
            )
            result = {
                "schema": "reachin.blender-compare-worker.v1",
                "sample_id": args.sample_id,
                "blender_version": bpy.app.version_string,
                "fault_srgb_optics": True,
                "native_plugin": native,
            }
        else:
            native = run_column_native(
                recipe_path, recipe, lib_path, scene_cfg, out_dir, tmp, args.samples, fault_srgb_optics=False
            )
            legacy = run_column_legacy(pkg_dir, recipe, scene_cfg, out_dir, tmp, args.samples)
            result = {
                "schema": "reachin.blender-compare-worker.v1",
                "sample_id": args.sample_id,
                "blender_version": bpy.app.version_string,
                "fault_srgb_optics": False,
                "legacy_glb": legacy,
                "native_plugin": native,
            }

    (out_dir / "blender_worker_result.json").write_text(
        json.dumps(result, indent=2) + "\n", encoding="utf-8"
    )
    print(f"BLENDER_COMPARE_WORKER_OK sample={args.sample_id} blender={bpy.app.version_string}")


if __name__ == "__main__":
    main()
