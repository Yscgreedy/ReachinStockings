"""Render paired high-light evidence in a frozen, owner-authorized Blender scene."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import sys

import bpy
from bpy_extras.object_utils import world_to_camera_view
from mathutils import Vector
from mathutils.bvhtree import BVHTree
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from highlight_profiles import LegTrack, measure_leg_profiles


def sha_file(path):
    with path.open("rb") as src:
        return hashlib.file_digest(src, "sha256").hexdigest()


def image_rgb(path):
    image = bpy.data.images.load(str(path), check_existing=False)
    try:
        if not image.is_float or image.colorspace_settings.interop_id != "lin_rec709_scene":
            raise ValueError(f"Expected linear Rec.709 floating-point EXR: {path}")
        w, h = image.size
        raw = np.empty(w*h*4, dtype=np.float32)
        image.pixels.foreach_get(raw)
        return raw.reshape(h, w, 4)[:, :, :3].copy()
    finally:
        bpy.data.images.remove(image)


def scene_size(scene):
    return tuple(int(x*scene.render.resolution_percentage/100) for x in
                 (scene.render.resolution_x, scene.render.resolution_y))


def projected_tracks(scene, backing, coordinates):
    """Pose-aligned backing landmarks from authored source Z slices."""
    neutral = np.asarray([list(v.co) for v in backing.data.vertices])
    if len(neutral) < 50 or len(coordinates) != 5:
        raise ValueError("Backing or authored landmark contract invalid")
    ev = backing.evaluated_get(bpy.context.evaluated_depsgraph_get())
    if len(ev.data.vertices) != len(neutral):
        raise ValueError("Backing vertex identity changed; author explicit pixel landmarks")
    w, h = scene_size(scene)
    report = {}
    for name, side, sign in (("left", 1, 1), ("right", 2, -1)):
        xy = []
        for target_z in coordinates:
            eligible = np.flatnonzero(sign * neutral[:, 0] > 0.02)
            # At the instep the nearest Z section can include heel and toe.
            # Select the actual same source subset for both posed rendering conditions.
            if target_z == coordinates[-1]:
                eligible = eligible[neutral[eligible, 1] < np.median(neutral[eligible, 1])]
            if len(eligible) < 16:
                raise ValueError("Insufficient side landmarks")
            rank = eligible[np.argsort(abs(neutral[eligible, 2]-target_z), kind="stable")[:16]]
            centroid = sum((ev.matrix_world @ ev.data.vertices[int(i)].co for i in rank), Vector())/len(rank)
            p = world_to_camera_view(scene, scene.camera, centroid)
            xy.append((p.x*w-0.5, p.y*h-0.5))
        report[name] = LegTrack(side, tuple(xy))
    return report


def first_hit_arrays(scene, garment):
    """Keep the actual body/prop/stocking occlusions distinct from the isolated side."""
    camera = scene.camera
    if camera is None or camera.data.type not in {"PERSP", "ORTHO"}:
        raise ValueError("Expected fixed perspective or orthographic camera")
    eval_graph = bpy.context.evaluated_depsgraph_get()
    world_vertices, tris, owners = [], [], []
    side_triangles = {1: [], 2: []}
    for obj in scene.objects:
        if obj.hide_render or not obj.visible_camera or obj.type not in {"MESH", "CURVE", "SURFACE", "FONT"}:
            continue
        evaluated = obj.evaluated_get(eval_graph)
        mesh = evaluated.to_mesh()
        try:
            mesh.calc_loop_triangles()
            offset = len(world_vertices)
            world_vertices.extend(evaluated.matrix_world @ v.co for v in mesh.vertices)
            for trisrc in mesh.loop_triangles:
                vtx = tuple(trisrc.vertices)
                t = tuple(i+offset for i in vtx)
                owner = 0
                if obj == garment:
                    if len(mesh.vertices) != len(garment.data.vertices):
                        raise ValueError("Stocking vertex identity changed")
                    rest_x = [garment.data.vertices[i].co.x for i in vtx]
                    if min(rest_x) > 0:
                        owner = 1
                    elif max(rest_x) < 0:
                        owner = 2
                    if owner:
                        side_triangles[owner].append(t)
                owners.append(owner)
                tris.append(t)
        finally:
            evaluated.to_mesh_clear()
    if not all(side_triangles.values()):
        raise ValueError("No isolated left/right garment triangle sets")
    entire = BVHTree.FromPolygons(world_vertices, tris, all_triangles=True)
    side_bvhs = {k: BVHTree.FromPolygons(world_vertices, v, all_triangles=True) for k,v in side_triangles.items()}
    w, h = scene_size(scene)
    frame = camera.data.view_frame(scene=scene)
    xmin, xmax = min(v.x for v in frame), max(v.x for v in frame)
    ymin, ymax = min(v.y for v in frame), max(v.y for v in frame)
    z = frame[0].z
    mat = camera.matrix_world.normalized()
    location = camera.matrix_world.translation
    rotation = camera.matrix_world.to_quaternion()
    perspective = camera.data.type == "PERSP"
    ortho_dir = rotation @ Vector((0, 0, -1))
    arr = np.zeros((h, w), dtype=np.uint8)
    support = {k: np.zeros_like(arr, dtype=bool) for k in side_bvhs}
    for y in range(h):
        yy = ymin + (y+0.5)/h*(ymax-ymin)
        for x in range(w):
            xx = xmin + (x+0.5)/w*(xmax-xmin)
            pixel = Vector((xx, yy, z))
            ray = (rotation@pixel).normalized() if perspective else ortho_dir
            origin = location if perspective else mat @ Vector((xx, yy, 0))
            start = origin+ray*camera.data.clip_start
            limit = camera.data.clip_end-camera.data.clip_start
            _, _, idx, _ = entire.ray_cast(start, ray, limit)
            if idx is not None:
                arr[y, x] = owners[idx]
            for k, bv in side_bvhs.items():
                support[k][y, x] = bv.ray_cast(start, ray, limit)[2] is not None
    return arr, support


def scene_contract(scene, garment):
    def mesh_identity(o):
        ev = o.evaluated_get(bpy.context.evaluated_depsgraph_get())
        m = ev.to_mesh()
        try:
            m.calc_loop_triangles()
            coords = np.asarray([list(ev.matrix_world@v.co) for v in m.vertices], dtype="<f4")
            indices = np.asarray([list(t.vertices) for t in m.loop_triangles], dtype="<i4")
            uv = np.asarray([list(x.uv) for x in m.uv_layers.active.data], dtype="<f4") if m.uv_layers.active else np.empty(0)
            return hashlib.sha256(coords.tobytes()+indices.tobytes()+uv.tobytes()).hexdigest()
        finally:
            ev.to_mesh_clear()

    cam = scene.camera
    return {"engine": scene.render.engine, "device": scene.cycles.device,
            "camera": {"world": [list(row) for row in cam.matrix_world],
                       "type": cam.data.type, "lens_mm": cam.data.lens,
                       "angle": cam.data.angle, "ortho_scale": cam.data.ortho_scale,
                       "shift_xy": [cam.data.shift_x, cam.data.shift_y],
                       "pixel_aspect_xy": [scene.render.pixel_aspect_x, scene.render.pixel_aspect_y]},
            "size_xy": scene_size(scene), "samples": scene.cycles.samples,
            "adaptive": scene.cycles.use_adaptive_sampling, "denoise": scene.cycles.use_denoising,
            "color_management": {"display": scene.view_settings.view_transform,
                "look": scene.view_settings.look, "exposure": scene.view_settings.exposure,
                "gamma": scene.view_settings.gamma},
            "lights": {o.name: {"type": o.data.type, "world": [list(r) for r in o.matrix_world],
                                "shape": getattr(o.data, "shape", None),
                                "size_m": getattr(o.data, "size", None), "size_y_m": getattr(o.data, "size_y", None),
                                "power_w": o.data.energy, "rgb": list(o.data.color), "visible": not o.hide_render}
                       for o in scene.objects if o.type == "LIGHT"},
            "geometry": {o.name: {"mesh_sha": mesh_identity(o), "hide_render": o.hide_render}
                         for o in scene.objects if o.type in {"MESH", "CURVE", "SURFACE", "FONT"}},
            "garment": garment.name}


def capture(scene, prefix, seed):
    scene.cycles.seed = seed
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.exr_codec = "ZIP"
    exr, png = prefix.with_suffix(".exr"), prefix.with_suffix(".png")
    scene.render.filepath = str(exr)
    if "FINISHED" not in bpy.ops.render.render(write_still=True):
        raise RuntimeError(f"Cycles render failed: {prefix.name}")
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.render.image_settings.color_depth = "8"
    bpy.data.images["Render Result"].save_render(str(png), scene=scene)
    print("HIGHLIGHT_CAPTURE", prefix.name, seed, flush=True)
    return image_rgb(exr), {"seed": seed, "linear_exr": exr.name, "exr_sha256": sha_file(exr),
                            "display_png": png.name, "png_sha256": sha_file(png)}


def install_roughness_intervention(material, principled, roughness_mix):
    """QA only: mix original ORM.G with a declared constant, leave all else linked."""
    width, center = roughness_mix
    sock = principled.inputs["Roughness"]
    if len(sock.links) != 1 or sock.links[0].from_socket.name != "Green":
        raise ValueError("Expected exactly one plain ORM.G roughness source")
    tree = material.node_tree
    source = sock.links[0].from_socket
    tree.links.remove(sock.links[0])
    mix = tree.nodes.new("ShaderNodeMath")
    mix.operation = "MULTIPLY_ADD"
    mix.label = "QA only: local roughness attenuation"
    mix.inputs[1].default_value = width
    mix.inputs[2].default_value = (1-width)*center
    tree.links.new(source, mix.inputs[0])
    tree.links.new(mix.outputs[0], sock)
    return mix, source


def run(args):
    if bpy.app.version != (5, 3, 0):
        raise ValueError("This QA route requires Blender 5.3.0")
    scene = bpy.context.scene
    if scene.render.engine != "CYCLES" or scene.render.use_border:
        raise ValueError("Expected a full-frame Cycles scene with frozen camera/props")
    garment = scene.objects[args.garment]
    backing = scene.objects[args.backing]
    if garment.hide_render:
        raise ValueError("Expected the stocking to be visible in baseline")
    mats = [m for m in garment.data.materials if m and m.get("reachin_managed")]
    if len(garment.data.materials) != 1 or len(mats) != 1 or mats[0].users != 1:
        raise ValueError("Expected one private managed garment material")
    mat, = mats
    principled, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    spec = principled.inputs["Specular IOR Level"]
    original_spec = float(spec.default_value)
    if spec.is_linked or not 0 < original_spec <= 1:
        raise ValueError("Expected a nonzero unlinked primary specular control")
    scene.cycles.device = "CPU"
    scene.cycles.samples = args.samples
    scene.cycles.use_denoising = False
    scene.cycles.use_adaptive_sampling = False
    scene.render.resolution_percentage = args.percentage
    scene.render.threads_mode = "FIXED"
    scene.render.threads = args.threads
    bpy.context.view_layer.update()
    if args.tracks:
        obj = json.loads(args.tracks.read_text(encoding="utf-8"))
        tracks = {name: LegTrack(v["mask_id"], tuple(tuple(p) for p in v["anchors_px"]))
                  for name, v in obj.items()}
    else:
        tracks = projected_tracks(scene, backing, args.landmark_z_m)
    ids, supports = first_hit_arrays(scene, garment)
    original_contract = scene_contract(scene, garment)
    args.out.mkdir(parents=True, exist_ok=False)
    np.savez_compressed(args.out/"first-hit.npz", first_hit_ids=ids, left=supports[1], right=supports[2])
    report = {"blender": bpy.app.version_string, "build": bpy.app.build_hash.decode(),
              "scene_input_sha256": sha_file(Path(bpy.data.filepath)),
              "scope": "QA-only graph interventions; no fitter or production defaults changed",
              "contract": original_contract,
              "mask_contract": "bottom-left camera rays, x>0 left neutral, x<0 right neutral, mixed-side faces excluded",
              "first_hit_sha256": sha_file(args.out/"first-hit.npz"), "conditions": {},
              "landmarks_source": str(args.tracks.name) if args.tracks else {"backing_neutral_z_m": args.landmark_z_m}}
    garment.hide_render = True
    bare, report["bare"] = capture(scene, args.out/"bare", args.seed)
    garment.hide_render = False
    conditions = {"baseline": None}
    if args.roughness_mix:
        conditions["attenuated_roughness_variation"] = tuple(args.roughness_mix)
    for tag, params in conditions.items():
        if params is not None:
            mix, source = install_roughness_intervention(mat, principled, params)
        lanes = {}
        frames = []
        for k, seed in enumerate((args.seed,args.seed+31) if not args.single_seed else (args.seed,)):
            for mode, val in (("on",original_spec),("zero",0.0)):
                spec.default_value = val
                if scene_contract(scene, garment) != original_contract:
                    raise RuntimeError("Fixed geometry, camera, lighting, or render settings drifted")
                label = f"{tag}-{mode}-{k}"
                frame, lanes[label] = capture(scene, args.out/label, seed)
                lanes[label]["Specular IOR Level"] = val
                frames.append(frame)
        if params is not None:
            mat.node_tree.nodes.remove(mix)
            mat.node_tree.links.new(source, principled.inputs["Roughness"])
        spec.default_value = original_spec
        report["conditions"][tag] = {"frames": lanes, "qa_roughness_mix": params,
                "profiles": measure_leg_profiles(frames[0], ids, tracks, spec_off_rgb=frames[1],
                  repeat_rgb=frames[2] if len(frames)==4 else None,
                  repeat_spec_off_rgb=frames[3] if len(frames)==4 else None,
                  bare_rgb=bare, side_support=supports)}
        (args.out/"report.json").write_text(json.dumps(report, indent=2, allow_nan=False)+"\n", encoding="utf-8")
    print("BLENDER53_PAIRED_TRANSVERSE_HIGHLIGHT_PASS", flush=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--garment", required=True)
    p.add_argument("--backing", required=True)
    p.add_argument("--tracks", type=Path)
    p.add_argument("--landmark-z-m", nargs=5, type=float, default=(0.69,0.51,0.34,0.17,0.085))
    p.add_argument("--samples", type=int, default=64)
    p.add_argument("--percentage", type=int, default=50)
    p.add_argument("--threads", type=int, default=2)
    p.add_argument("--seed", type=int, default=671)
    p.add_argument("--single-seed", action="store_true")
    p.add_argument("--roughness-mix", nargs=2, type=float, metavar=("ORIGINAL_FRACTION", "CONSTANT"))
    a = p.parse_args(sys.argv[sys.argv.index("--")+1:])
    if not (1 <= a.samples <= 1024 and 10 <= a.percentage <= 100 and 1 <= a.threads <= 8
            and 0 <= a.seed <= 2**30
            and (a.roughness_mix is None or all(0 <= x <= 1 for x in a.roughness_mix))):
        p.error("Out-of-range capture setting")
    run(a)


if __name__ == "__main__":
    main()
