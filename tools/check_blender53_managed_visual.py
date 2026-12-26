"""Controlled Cycles A/B of the managed GLB Tangent link, not a beauty score.

Actual mode requires two CLI-generated packages from the shipped CC0 neutral
recipe fixtures. A and B are the **same** fully configured managed import;
remove/restore only its new UV Tangent link, then repeat A. The independent
standard import is used for raw KHR and geometry controls, not for a misleading
render comparison of distinct material graphs. No image is uploaded or retained.
"""
from __future__ import annotations

import argparse
from array import array
import hashlib
import json
import math
from pathlib import Path
import struct
import sys
import tempfile
import time

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_blender53_managed_axis import MANAGED, current_axis, run_import, template_text

BODY = ROOT / "crates/reachin-body/assets/mannequins/cc0_female_lower.obj"
RECIPES = {
    "charcoal": ROOT / "validation/asset-v1/charcoal-tangent97.rsk.json",
    "mist": ROOT / "validation/asset-v1/mist-tangent97.rsk.json",
}
WIDTH, HEIGHT, SAMPLES, SEED = 192, 256, 24, 37
CAMERA = (0.26, -1.65, 0.54)
TARGET = (0.0, 0.0, 0.54)
ORTHO_SCALE = 1.25
LIGHTS = (
    ((-0.92, -1.10, 0.77), 140.0, 0.23, 1.25),
    ((0.98, -0.70, 0.60), 95.0, 0.36, 1.30),
)
BANDS = ((.10, .35), (.35, .60), (.60, .85))
PROFILE_BANDS = tuple(zip((.1, .225, .35, .475, .60, .725), (.225, .35, .475, .60, .725, .85)))


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def package_hashes(package):
    names = ("stocking_lod0.glb", "recipe.rsk.json", "openpbr_material.json",
             "manifest.json", "import_blender.py")
    paths = [package / name for name in names]
    paths.extend(sorted((package / "textures").glob("*.png")))
    assert len(paths) >= len(names) + 7
    return {p.relative_to(package).as_posix(): sha(p) for p in paths}


def assert_recipe_subset(actual, expected, path="recipe"):
    # Export may materialize defaults or round f32 differently, not change an
    # authored fixture value. The informal source-only name is not Recipe IR.
    if isinstance(expected, dict):
        assert isinstance(actual, dict), path
        for key, value in expected.items():
            assert key in actual, (path, key)
            assert_recipe_subset(actual[key], value, path + "." + key)
    elif isinstance(expected, list):
        assert isinstance(actual, list) and len(expected) == len(actual), path
        for index, (a, b) in enumerate(zip(actual, expected)):
            assert_recipe_subset(a, b, f"{path}[{index}]")
    elif type(expected) in (float, int):
        assert type(actual) in (float, int) and math.isfinite(actual)
        assert math.isclose(actual, expected, rel_tol=1e-6, abs_tol=1e-7), (path, actual, expected)
    else:
        assert type(actual) is type(expected) and actual == expected, (path, actual, expected)


def surface(obj):
    """Evaluated world-space mesh, actual triangles and corner UV byte digest."""
    bpy.context.view_layer.update()
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    mesh = evaluated.to_mesh()
    try:
        mesh.calc_loop_triangles()
        vertices = [tuple(evaluated.matrix_world @ v.co) for v in mesh.vertices]
        triangles = [tuple(t.vertices) for t in mesh.loop_triangles]
        assert vertices and triangles
        assert all(math.isfinite(v) for p in vertices for v in p)
        assert all(len(set(t)) == 3 for t in triangles)
        uv = mesh.uv_layers.active
        coords = array("f", [0.0]) * (2 * len(mesh.loops))
        if uv is not None:
            uv.uv.foreach_get("vector", coords)
        assert all(math.isfinite(x) for x in coords)
        normals = array("f", [0.0]) * (3*len(mesh.loops))
        mesh.corner_normals.foreach_get("vector", normals)
        assert len(mesh.corner_normals) == len(mesh.loops) and all(math.isfinite(x) for x in normals)
        digest = hashlib.sha256()
        digest.update(struct.pack("<4I", len(vertices), len(triangles), len(coords), len(normals)))
        for v in vertices:
            digest.update(struct.pack("<3d", *v))
        for tri, loop_tri in zip(triangles, mesh.loop_triangles):
            digest.update(struct.pack("<6I", *tri, *loop_tri.loops))
        for value in (*coords, *normals):
            digest.update(struct.pack("<f", value))
        return vertices, triangles, {
            "vertices": len(vertices), "triangles": len(triangles),
            "uv": uv.name if uv is not None else None,
            "corner_normals": len(normals)//3,
            "bounds_m": [[min(v[i] for v in vertices), max(v[i] for v in vertices)] for i in range(3)],
            "sha256": digest.hexdigest(),
        }
    finally:
        evaluated.to_mesh_clear()


def only_stocking():
    # Blender may generate helper geometry for armature bone visual shapes.
    obj, = [o for o in bpy.context.scene.objects
            if o.type == "MESH" and any(slot.material for slot in o.material_slots)]
    mat, = obj.data.materials
    return obj, mat


def read_bundled_body():
    # The standard fixture uses the same explicit metre, Y-up, +Z-forward
    # bundled source and contact-test centering convention. Neutral backing
    # is a demonstration prop, not a calibrated skin or pose reconstruction.
    vertices, faces = [], []
    for line in BODY.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if parts and parts[0] == "v":
            vertices.append(tuple(map(float, parts[1:4])))
        if parts and parts[0] == "f":
            faces.append(tuple(int(p.split("/")[0])-1 for p in parts[1:]))
    xs, ys, _zs = zip(*vertices)
    center_x = (min(xs)+max(xs))/2
    floor_y = min(ys)
    verts = [(x-center_x, -z, y-floor_y) for x, y, z in vertices]
    mesh = bpy.data.meshes.new("Bundled neutral backing")
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    for polygon in mesh.polygons:
        polygon.use_smooth = True
    obj = bpy.data.objects.new("Bundled CC0 backing", mesh)
    bpy.context.scene.collection.objects.link(obj)
    attach_backing_material(obj)
    return obj


def attach_backing_material(obj):
    mat = bpy.data.materials.new("Fixed uncalibrated backing")
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    bsdf.inputs["Base Color"].default_value = (.70, .52, .41, 1)
    bsdf.inputs["Roughness"].default_value = .58
    obj.data.materials.append(mat)


def setup_scene():
    scene = bpy.context.scene
    assert bpy.data.colorspace.working_space_interop_id == "lin_rec709_scene"
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = SAMPLES
    scene.cycles.seed = SEED
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_denoising = False
    # An explicit unit-width BOX footprint keeps the geometrically eroded
    # background control separate from the silhouette reconstruction filter.
    scene.cycles.pixel_filter_type = "BOX"
    scene.cycles.filter_width = 1.0
    scene.cycles.max_bounces = 4
    scene.cycles.transparent_max_bounces = 8
    scene.cycles.glossy_bounces = 2
    scene.cycles.diffuse_bounces = 1
    scene.render.threads_mode = "FIXED"
    scene.render.threads = 2
    scene.render.resolution_x, scene.render.resolution_y = WIDTH, HEIGHT
    scene.render.resolution_percentage = 100
    scene.render.pixel_aspect_x = scene.render.pixel_aspect_y = 1.0
    scene.render.use_compositing = False
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.exr_codec = "ZIP"
    scene.view_settings.view_transform = "Raw"
    scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0

    scene.world = bpy.data.worlds.new("Fixed neutral environment")
    background = scene.world.node_tree.nodes.get("Background")
    background.inputs["Color"].default_value = (.13, .13, .13, 1)
    background.inputs["Strength"].default_value = .6
    cam = bpy.data.objects.new("Fixed view", bpy.data.cameras.new("Fixed view"))
    scene.collection.objects.link(cam)
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = ORTHO_SCALE
    cam.location = CAMERA
    cam.rotation_euler = (Vector(TARGET)-cam.location).to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam
    lights = []
    for index, (position, power, width, height) in enumerate(LIGHTS):
        data = bpy.data.lights.new(f"Fixed strip {index}", "AREA")
        data.shape = "RECTANGLE"
        data.size, data.size_y, data.energy = width, height, power
        light = bpy.data.objects.new(data.name, data)
        scene.collection.objects.link(light)
        light.location = position
        light.rotation_euler = (Vector(TARGET)-light.location).to_track_quat("-Z", "Y").to_euler()
        lights.append(light)
    bpy.context.view_layer.update()
    return scene, cam, lights


def value_repr(value):
    if type(value) in (str, bool, int, float) or value is None:
        return value
    try:
        return tuple(float(v) for v in value)
    except (TypeError, ValueError):
        return str(value)


def material_snapshot(mat, tangent):
    """All other graph links/socket defaults and image identities remain fixed."""
    tree = mat.node_tree
    nodes = []
    for node in tree.nodes:
        nodes.append((node.name, node.bl_idname, node.label, node.as_pointer(),
                      tuple((s.identifier, value_repr(getattr(s, "default_value", None))) for s in node.inputs),
                      getattr(node, "uv_map", None), getattr(node, "direction_type", None),
                      getattr(getattr(node, "image", None), "name", None),
                      getattr(getattr(node, "node_tree", None), "name", None)))
    links = [(l.from_node.name, l.from_socket.identifier, l.to_node.name, l.to_socket.identifier)
             for l in tree.links if l.to_socket != tangent]
    return tuple(sorted(nodes)), tuple(sorted(links))


def scene_snapshot(scene, cam, lights, stock, body):
    world = scene.world.node_tree.nodes.get("Background")
    settings = (scene.render.engine, scene.cycles.device, scene.cycles.seed, scene.cycles.samples,
                scene.cycles.use_adaptive_sampling, scene.cycles.use_denoising,
                scene.cycles.pixel_filter_type, scene.cycles.filter_width, scene.cycles.max_bounces,
                scene.cycles.transparent_max_bounces, scene.cycles.glossy_bounces, scene.cycles.diffuse_bounces,
                scene.frame_current, scene.render.film_transparent, scene.render.use_compositing,
                scene.render.resolution_x, scene.render.resolution_y, scene.render.resolution_percentage,
                scene.view_settings.view_transform, scene.view_settings.look,
                scene.view_settings.exposure, scene.view_settings.gamma,
                scene.camera.as_pointer(), cam.data.ortho_scale,
                tuple(v for row in cam.matrix_world for v in row),
                tuple(world.inputs["Color"].default_value), world.inputs["Strength"].default_value,
                tuple((tuple(v for row in l.matrix_world for v in row), l.data.energy,
                       l.data.size, l.data.size_y, tuple(l.data.color))
                      for l in lights))
    return settings, surface(stock)[2], surface(body)[2]


def ray_masks(scene, cam, stock, body):
    verts, triangles, receipt = surface(stock)
    body_verts, body_triangles, _ = surface(body)
    cloth = BVHTree.FromPolygons(verts, triangles, all_triangles=True)
    backing = BVHTree.FromPolygons(body_verts, body_triangles, all_triangles=True)
    frame = cam.data.view_frame(scene=scene)
    x0, x1 = min(v.x for v in frame), max(v.x for v in frame)
    y0, y1 = min(v.y for v in frame), max(v.y for v in frame)
    c2w = cam.matrix_world
    forward = c2w.to_quaternion() @ Vector((0, 0, -1))
    low, high = receipt["bounds_m"][2]
    assert .5 < high-low < 1.4, receipt
    heights = {}
    empty = set()
    for row in range(HEIGHT):  # EXR pixels use Blender's bottom-left image coordinates.
        for col in range(WIDTH):
            idx = row*WIDTH + col
            x = x0 + (col + .5)/WIDTH*(x1-x0)
            y = y0 + (row + .5)/HEIGHT*(y1-y0)
            origin = c2w @ Vector((x, y, 0))
            hit, _, _, dist = cloth.ray_cast(origin, forward, 8.0)
            _, _, _, body_dist = backing.ray_cast(origin, forward, 8.0)
            if dist is None and body_dist is None:
                empty.add(idx)
            # Screen-space front-shell geometry mask, not opacity or physical
            # contact. Allow the existing 0.2mm fit tolerance in ray ordering.
            if dist is not None and (body_dist is None or dist <= body_dist + .0002):
                heights[idx] = (hit.z-low)/(high-low)
    def interior(ids):
        return sorted(idx for idx in ids if 0 < idx%WIDTH < WIDTH-1 and WIDTH <= idx < WIDTH*(HEIGHT-1)
                      and all(idx+dy*WIDTH+dx in ids for dy in (-1,0,1) for dx in (-1,0,1)))
    front = interior(set(heights))
    bg = interior(empty)
    masks = {
        "interior_shell": front,
        "empty_background": bg,
        **{f"height_{i}": [idx for idx in front if start <= heights[idx] < end]
           for i, (start, end) in enumerate(BANDS)},
        **{f"profile_{i}": [idx for idx in front if start <= heights[idx] < end]
           for i, (start, end) in enumerate(PROFILE_BANDS)},
    }
    assert len(front) >= 1000 and len(bg) >= 1000, {k: len(v) for k,v in masks.items()}
    assert all(len(masks[f"height_{i}"]) >= 150 for i in range(len(BANDS)))
    assert all(len(masks[f"profile_{i}"]) >= 50 for i in range(len(PROFILE_BANDS)))
    return masks


def render(scene, path):
    scene.render.filepath = str(path)
    assert "FINISHED" in bpy.ops.render.render(write_still=True)
    img = bpy.data.images.load(str(path), check_existing=False)
    try:
        assert tuple(img.size) == (WIDTH, HEIGHT)
        assert img.colorspace_settings.interop_id == "lin_rec709_scene"
        data = array("f", [0]) * (4*WIDTH*HEIGHT)
        img.pixels.foreach_get(data)
    finally:
        bpy.data.images.remove(img)
    assert all(math.isfinite(x) for x in data)
    assert all(-1e-6 <= x for i,x in enumerate(data) if i%4 != 3)
    assert all(abs(data[i]-1.0) <= 1e-6 for i in range(3,len(data),4))
    return data


def luma(data, idx):
    i = 4*idx
    return .2126*data[i] + .7152*data[i+1] + .0722*data[i+2]


def statistics(values):
    ordered = sorted(values)
    n = len(ordered)
    q = lambda f: ordered[round(f*(n-1))]
    return {"mean": math.fsum(ordered)/n, "p10": q(.1), "p50": q(.5),
            "p90": q(.9), "p95": q(.95), "min": ordered[0], "max": ordered[-1]}


def metrics(old, new, repeat, ids):
    a, b, c = ([luma(data, i) for i in ids] for data in (old, new, repeat))
    delta = [y-x for x,y in zip(a,b)]
    replay = [abs(y-x) for x,y in zip(a,c)]
    diff = [abs(x) for x in delta]
    sa, sb, sr, sd = (statistics(x) for x in (a,b,replay,diff))
    # A descriptive resolution flag, not a required visual gain or photo score.
    floor = max(1e-6, 5*sr["mean"])
    return {
        "pixels": len(ids), "old_luma": sa, "managed_luma": sb,
        "signed_mean_delta": math.fsum(delta)/len(ids),
        "abs_delta": sd, "repeat_abs_delta": sr,
        "mean_rgb_old": [math.fsum(old[4*i+k] for i in ids)/len(ids) for k in range(3)],
        "mean_rgb_managed": [math.fsum(new[4*i+k] for i in ids)/len(ids) for k in range(3)],
        # Opposite channel errors can cancel in luminance. Keep RGB maxima
        # separately and use them in the repeat/background negative controls.
        "rgb_max_abs_delta": [max(abs(new[4*i+k]-old[4*i+k]) for i in ids) for k in range(3)],
        "repeat_rgb_max_abs_delta": [max(abs(repeat[4*i+k]-old[4*i+k]) for i in ids) for k in range(3)],
        "signal_floor": floor, "signal_above_repeat_floor": sd["mean"] > floor,
    }


def compare(stock, mat, body, temporary, label):
    scene, cam, lights = setup_scene()
    bsdf, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    tangent = bsdf.inputs["Tangent"]
    source_link, = tangent.links
    source = source_link.from_socket
    assert source_link.from_node.bl_idname == "ShaderNodeTangent"
    assert source_link.from_node.direction_type == "UV_MAP"
    assert source_link.from_node.label == "Reachin GLB explicit UV basis"
    tree = mat.node_tree
    snapshot = scene_snapshot(scene, cam, lights, stock, body)
    assert scene.cycles.pixel_filter_type == "BOX" and scene.cycles.filter_width == 1.0
    graph = material_snapshot(mat, tangent)
    masks = ray_masks(scene, cam, stock, body)
    states = {}
    renders = {}
    for mode in ("old_implicit", "managed", "old_repeat"):
        for link in list(tangent.links):
            tree.links.remove(link)
        if mode == "managed":
            tree.links.new(source, tangent)
            assert tangent.is_linked and tangent.links[0].from_socket == source
        else:
            assert not tangent.is_linked
        bpy.context.view_layer.update()
        states[mode] = current_axis(mat)
        assert scene_snapshot(scene, cam, lights, stock, body) == snapshot, mode
        assert material_snapshot(mat, tangent) == graph, mode
        renders[mode] = render(scene, temporary / f"{label}-{mode}.exr")
    assert states["old_implicit"] == states["old_repeat"]
    assert states["old_implicit"]["tangent"] is None and states["managed"]["tangent"] is not None
    assert all(states["old_implicit"][k] == states["managed"][k] for k in ("strength", "rotation"))
    old, new, repeat = (renders[x] for x in ("old_implicit","managed","old_repeat"))
    report = {k: metrics(old,new,repeat,ids) for k, ids in masks.items()}
    global_metrics = metrics(old, new, repeat, range(WIDTH*HEIGHT))
    # Ensure finite, nontrivial images, real illuminated shell ROI, and a
    # tight same-scene replay. No threshold for the A/B product effect itself.
    for entry in (report["interior_shell"], *(report[f"height_{i}"] for i in range(len(BANDS)))):
        for key in ("old_luma", "managed_luma"):
            assert entry[key]["mean"] > 1e-5 and entry[key]["max"]-entry[key]["min"] > 1e-4, (label,key,entry)
    assert global_metrics["repeat_abs_delta"]["mean"] <= 2e-6
    assert global_metrics["repeat_abs_delta"]["max"] <= 2e-4
    assert max(global_metrics["repeat_rgb_max_abs_delta"]) <= 2e-4, global_metrics
    assert report["empty_background"]["abs_delta"]["mean"] <= 2e-6
    assert report["empty_background"]["abs_delta"]["max"] <= 2e-4, report["empty_background"]
    assert max(report["empty_background"]["rgb_max_abs_delta"]) <= 2e-4, report["empty_background"]
    tree.links.new(source, tangent)
    assert current_axis(mat) == states["managed"]
    assert material_snapshot(mat, tangent) == graph
    return {"stocking_geometry": snapshot[1], "backing_geometry": snapshot[2],
            "settings": {"size": [WIDTH,HEIGHT], "samples": SAMPLES, "seed": SEED, "camera_m": CAMERA,
                         "target_m": TARGET, "ortho_scale": ORTHO_SCALE, "lights": LIGHTS,
                         "pixel_filter": ["BOX", 1.0],
                         "device": "Cycles CPU", "linear_color": "lin_rec709_scene"},
            "states": states, "same_scene_other_graph_links_and_geometry": True,
            "whole_image": global_metrics, "regions": report,
            "profile_bands_normalized_world_height": PROFILE_BANDS}


def raw_tangent_default(mat):
    bsdf, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    assert not bsdf.inputs["Anisotropic"].is_linked and not bsdf.inputs["Anisotropic Rotation"].is_linked
    return tuple(bsdf.inputs["Tangent"].default_value)


def actual(label, package, temporary):
    started = time.perf_counter()
    hashes = package_hashes(package)
    source = RECIPES[label]
    authored = json.loads(source.read_text(encoding="utf-8"))
    authored.pop("name", None)
    saved = json.loads((package/"recipe.rsk.json").read_text(encoding="utf-8"))
    assert_recipe_subset(saved, authored)
    manifest = json.loads((package/"manifest.json").read_text(encoding="utf-8"))
    assert manifest["body_mesh_source"] == "builtin_cc0_female_lower"
    assert manifest["accessories"]["count"] == 0 and manifest["accessories"]["part_count"] == 0
    assert (package/"import_blender.py").read_text(encoding="utf-8") == template_text()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(package/"stocking_lod0.glb"))
    raw_obj, raw_mat = only_stocking()
    raw = current_axis(raw_mat)
    raw_default = raw_tangent_default(raw_mat)
    raw_geometry = surface(raw_obj)[2]
    assert raw["tangent"] is None and raw["mode"] is None and abs(raw["rotation"]-.25) < 1e-6
    assert raw["strength"] > 0
    bpy.ops.wm.read_factory_settings(use_empty=True)
    result = run_import(package)
    assert result["glb_axis_mode"] == MANAGED
    stock, = result["imported_meshes"]
    mat = result["mat"]
    managed = current_axis(mat)
    assert managed["mode"] == MANAGED and managed["tangent"] is not None
    assert abs(managed["strength"]-raw["strength"]) < 1e-6
    assert abs(managed["rotation"]-raw["rotation"]) < 1e-6
    assert raw_tangent_default(mat) == raw_default
    assert surface(stock)[2] == raw_geometry
    body = read_bundled_body()
    report = compare(stock, mat, body, temporary, label)
    assert report["stocking_geometry"] == raw_geometry
    assert package_hashes(package) == hashes
    report.update({"recipe_fixture": source.relative_to(ROOT).as_posix(),
                   "source_recipe_sha256": sha(source), "package_hashes": hashes,
                   "body_source_sha256": sha(BODY), "raw_gltf_state": raw,
                   "raw_and_managed_unlinked_tangent_default": raw_default,
                   "fixture_elapsed_s": time.perf_counter()-started})
    return report


def cylinders(name, radius, height):
    # Minimal local smoke-test geometry only; never counts as CLI product data.
    points, faces = [], []
    segments, rings = 48, 20
    for cx in (-.095,.095):
        base = len(points)
        for row in range(rings+1):
            z = .05 + height*row/rings
            for i in range(segments):
                theta = 2*math.pi*i/segments
                r = radius*(.8+.2*math.sin(math.pi*row/rings))
                points.append((cx+r*math.cos(theta), r*math.sin(theta), z))
        for row in range(rings):
            for i in range(segments):
                a = base+row*segments+i
                b = base+row*segments+(i+1)%segments
                faces.append((a,b,b+segments,a+segments))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(points, [], faces); mesh.update()
    uv = mesh.uv_layers.new(name="UVMap")
    for p in mesh.polygons:
        p.use_smooth = True
        row, i = divmod(p.index%(rings*segments), segments)
        corners = ((i/segments, row/rings), ((i+1)/segments, row/rings),
                   ((i+1)/segments, (row+1)/rings), (i/segments, (row+1)/rings))
        for loop, coord in zip(p.loop_indices, corners):
            uv.uv[loop].vector = coord
    obj = bpy.data.objects.new(name,mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def synthetic(temporary):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    stock, body = cylinders("Synthetic shell",.075,.95), cylinders("Synthetic backing",.071,.95)
    attach_backing_material(body)
    mat = bpy.data.materials.new("Synthetic A/B control")
    tree = mat.node_tree
    bsdf = tree.nodes.get("Principled BSDF")
    bsdf.inputs["Base Color"].default_value = (.05,.05,.05,1)
    bsdf.inputs["Roughness"].default_value = .28
    bsdf.inputs["Alpha"].default_value = .55
    bsdf.inputs["Anisotropic"].default_value = .8
    bsdf.inputs["Anisotropic Rotation"].default_value = .25
    tangent = tree.nodes.new("ShaderNodeTangent")
    tangent.direction_type = "UV_MAP"
    tangent.uv_map = "UVMap"
    tangent.label = "Reachin GLB explicit UV basis"
    tree.links.new(tangent.outputs["Tangent"],bsdf.inputs["Tangent"])
    mat["reachin_glb_anisotropy_mode"] = MANAGED
    stock.data.materials.append(mat)
    result = compare(stock, mat, body, temporary, "synthetic")
    assert result["regions"]["interior_shell"]["signal_above_repeat_floor"]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--charcoal", type=Path)
    parser.add_argument("--mist", type=Path)
    parser.add_argument("--synthetic", action="store_true")
    args = parser.parse_args(sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else [])
    assert bpy.app.version[:2] == (5,3)
    with tempfile.TemporaryDirectory(prefix="reachin-managed-visual-") as temp:
        temporary = Path(temp)
        if args.synthetic:
            assert args.charcoal is None and args.mist is None
            print("BLENDER53_MANAGED_VISUAL_SYNTHETIC_PASS " + json.dumps(synthetic(temporary), allow_nan=False))
        else:
            assert args.charcoal is not None and args.mist is not None
            assert args.charcoal.resolve() != args.mist.resolve()
            reports = {label: actual(label, getattr(args,label).resolve(), temporary) for label in RECIPES}
            assert reports["charcoal"]["source_recipe_sha256"] != reports["mist"]["source_recipe_sha256"]
            assert reports["charcoal"]["package_hashes"]["stocking_lod0.glb"] != reports["mist"]["package_hashes"]["stocking_lod0.glb"]
            print("BLENDER53_MANAGED_VISUAL_PRODUCT_PASS " + json.dumps({
                "schema": "reachin-managed-glb-visual-ab.v1", "blender": bpy.app.version_string,
                "evidence": "actual CLI packages; fixed controlled A/B/A; linear numeric only; no photo-quality claim",
                "recipes": reports,
            }, allow_nan=False))


if __name__ == "__main__":
    main()
