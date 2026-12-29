"""Render and measure #232/#218 on an installed, native Standard LOD0 garment."""

import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys

import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
original_path = sys.path[:]
sys.path[:0] = [str(HERE), str(ROOT / "tools")]
from test_native_attachment_addon import BRIDGE, LIB, OUT, configure_render, reference, refuse
from test_pose_optics_addon import fit_proxy
from render_optical_coupon_blender import exr_channels
from blender_full_leg_alpha_closure import CLOSURE_MATERIAL_NAMES, check_isolated_closure, make_isolated_closure
from strain_gradient_metrics import (
    ABSOLUTE_VISIBILITY_LIMIT, BANDS, INTERVENTION_LIMIT, REGIONS_M, SKIN_MIN_LUMA,
    CLOSURE_PROTOCOL, closure_capture_identity, closure_exr_note, closure_frame_note, closure_measurements, isolated_gradient_proof,
    direct_visibility, face_metrics, independent_seeds, region_id,
    relative_metrics, roi_masks, sample_repeat_u_clamp_v, summary,
)
sys.path[:] = original_path

RESOLUTION = (240, 352)
SKIN = (0.38, 0.183, 0.108)
LIGHTS = (
    ((-0.68, -0.95, 0.78), 80.0, 0.50),
    ((0.92, -0.68, 0.64), 80.0, 0.50),
)
MAX_GAP_M = 0.03
RAY_EPS_M = 4e-6
BEAUTY_SPP, TRANSFER_SPP = 32, 128
SEED, REPEAT_SEED = 251021, 251022
CLOSURE_MODE = os.getenv("REACHIN_FULL_LEG_CLOSURE_ISOLATION", "0")
if CLOSURE_MODE not in ("0", "1"):
    raise ValueError("REACHIN_FULL_LEG_CLOSURE_ISOLATION must be 0 or 1")
ISOLATE_CLOSURE = CLOSURE_MODE == "1"
CAMERAS = {
    "whole_leg": ((0.24, -1.9, 0.61), (0.115, -0.035, 0.375), 0.76,
                  ("thigh", "knee", "calf", "ankle")),
    # The wide view contains zero valid instep rim rays. An explicit second
    # view addresses the known coverage hole without relaxing visibility gates.
    "instep": ((1.9, -0.85, 0.42), (0.115, -0.035, 0.375), 0.17, ("instep",)),
}


def require(ok, message):
    if not bool(ok):
        raise ValueError(message)


def sha_file(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def sha_array(a):
    return hashlib.sha256(np.ascontiguousarray(a).tobytes()).hexdigest()


def aim(obj, location, target):
    obj.location = location
    obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()


def make_scene(body):
    configure_render(body)
    scene = bpy.context.scene
    require(bpy.data.colorspace.working_space_interop_id == "lin_rec709_scene", "expected scene-linear Rec.709")
    scene.render.resolution_x, scene.render.resolution_y = RESOLUTION
    scene.render.pixel_aspect_x = scene.render.pixel_aspect_y = 1.0
    scene.cycles.seed = SEED
    scene.cycles.transparent_max_bounces = 8
    scene.cycles.use_light_tree = False
    scene.cycles.pixel_filter_type = "BOX"
    scene.render.filter_size = 1.0
    scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0
    scene.camera.data.ortho_scale = 0.76
    target = (0.115, -0.035, 0.375)
    aim(scene.camera, (0.24, -1.9, 0.61), target)
    scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.0
    lamp = scene.objects["Key"]
    lamp.data.shape = "DISK"
    scene.objects["Fill"].data.energy = 0.0
    body.data.polygons.foreach_set("use_smooth", [True] * len(body.data.polygons))
    skin = bpy.data.materials.new("Controlled synthetic skin")
    skin.use_nodes = True
    node = skin.node_tree.nodes.get("Principled BSDF")
    node.inputs["Base Color"].default_value = (*SKIN, 1.0)
    node.inputs["Roughness"].default_value = 0.58
    body.data.materials.clear()
    body.data.materials.append(skin)
    return scene, lamp, skin, target


def geometry(obj, depsgraph):
    ev = obj.evaluated_get(depsgraph)
    mesh = ev.data
    require(mesh.polygons and all(len(f.vertices) == 3 for f in mesh.polygons), "requires triangulated evaluated mesh")
    pts = [ev.matrix_world @ v.co for v in mesh.vertices]
    faces = [tuple(p.vertices) for p in mesh.polygons]
    tree = BVHTree.FromPolygons(pts, faces, all_triangles=True)
    return pts, faces, mesh, tree, ev.matrix_world.to_3x3().inverted().transposed()


def barycentric(point, vertices):
    a, b, c = vertices
    e, f, p = b - a, c - a, point - a
    ee, ef, ff = e.dot(e), e.dot(f), f.dot(f)
    det = ee * ff - ef * ef
    require(det > 1e-12 * ee * ff, "degenerate projected surface triangle")
    v = (ff * e.dot(p) - ef * f.dot(p)) / det
    w = (ee * f.dot(p) - ef * e.dot(p)) / det
    u = 1 - v - w
    require(min(u, v, w) > -2e-3, "ray intersection is outside the original face")
    return u, v, w


def registration(scene, body, stocking, snapshot):
    deps = bpy.context.evaluated_depsgraph_get()
    vp, faces, mesh, shell, normal_transform = geometry(stocking, deps)
    bp, bf, _, backing, _ = geometry(body, deps)
    require(faces == list(zip(*[iter(snapshot["indices"])] * 3, strict=True)),
            "evaluated ray triangles lost the production snapshot order")
    require(bf == [tuple(p.vertices) for p in body.data.polygons],
            "paired body triangles differ from the neutral source")
    neutral_body = [body.matrix_world @ v.co for v in body.data.vertices]
    corner_normals = [normal_transform @ n.vector for n in mesh.corner_normals]
    uv = [Vector(t) for t in snapshot["uvs"]]
    w, h = RESOLUTION
    grid = (h, w)
    source_face = np.full(grid, -1, np.int32)
    body_face = np.full(grid, -1, np.int32)
    side = np.zeros(grid, np.uint8)
    region = np.zeros(grid, np.uint8)
    paired_skin = np.zeros(grid, bool)
    shell_bary = np.zeros((*grid, 3), np.float32)
    sample_uv = np.zeros((*grid, 2), np.float32)
    abs_cos = np.zeros(grid, np.float32)
    geom_cos = np.zeros(grid, np.float32)
    ray_gap = np.zeros(grid, np.float32)
    why = {k: 0 for k in ("miss", "no_body", "wrong_side_or_backface", "invalid_gap", "two_shell_hits", "paired")}
    corners = scene.camera.data.view_frame(scene=scene)
    lx, rx = min(v.x for v in corners), max(v.x for v in corners)
    by, ty = min(v.y for v in corners), max(v.y for v in corners)
    camera = scene.camera.matrix_world
    ray = (camera.to_3x3() @ Vector((0, 0, -1))).normalized()
    for j in range(h):
        for i in range(w):
            v = ty - (ty - by) * (j + 0.5) / h
            u = lx + (rx - lx) * (i + 0.5) / w
            start = camera @ Vector((u, v, 0))
            p, geom, fi, dist = shell.ray_cast(start, ray)
            if p is None:
                why["miss"] += 1
                continue
            ids = faces[fi]
            bary = barycentric(p, [vp[k] for k in ids])
            tc = sum((uv[k] * a for k, a in zip(ids, bary, strict=True)), Vector((0, 0)))
            normal = sum((corner_normals[k] * a for k, a in
                          zip(mesh.polygons[fi].loop_indices, bary, strict=True)), Vector()).normalized()
            source_face[j, i] = fi
            side[j, i] = 1  # verified sole native left-side output
            shell_bary[j, i], sample_uv[j, i] = bary, tc
            abs_cos[j, i] = min(1.0, abs(normal.dot(ray)))
            geom_cos[j, i] = min(1.0, -geom.dot(ray))
            q, body_normal, bi, depth = backing.ray_cast(start, ray)
            if q is None:
                why["no_body"] += 1
                continue
            body_ids = bf[bi]
            neutral = sum((neutral_body[k] * a for k, a in zip(
                body_ids, barycentric(q, [bp[k] for k in body_ids]), strict=True)), Vector())
            body_face[j, i] = bi
            region[j, i] = region_id(neutral)
            gap = depth - dist
            ray_gap[j, i] = gap
            if neutral.x <= 0 or body_normal.dot(ray) >= 0 or geom.dot(ray) >= 0 or normal.dot(ray) >= 0:
                why["wrong_side_or_backface"] += 1
            elif not 2 * RAY_EPS_M < gap <= MAX_GAP_M:
                why["invalid_gap"] += 1
            elif shell.ray_cast(p + RAY_EPS_M * ray, ray, gap - 2 * RAY_EPS_M)[0] is not None:
                why["two_shell_hits"] += 1
            else:
                paired_skin[j, i] = True
                why["paired"] += 1
    require(sum(why.values()) == w * h, "non-exhaustive ray eligibility")
    return {
        "source_face": source_face, "body_face": body_face, "side": side, "region": region,
        "barycentric": shell_bary, "paired_skin": paired_skin,
        "uv": sample_uv, "abs_ndotv": abs_cos, "geometric_front_ndotv": geom_cos,
        "camera_ray_gap_m": ray_gap,
    }, why


def rendered_rgb(scene, label, display=False, note=None):
    path = OUT / (label + ".exr")
    scene.render.filepath = str(path)
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.color_mode = "RGB"
    scene.render.use_stamp = False
    scene.render.use_stamp_note = note is not None
    if note is not None:
        scene.render.stamp_note_text = note
    bpy.ops.render.render(write_still=True)
    if note is not None:
        require(closure_exr_note(path) == note, f"{label}: native EXR role metadata mismatch")
    channels = exr_channels(path)
    require(channels == dict(R=2, G=2, B=2), f"{label}: expected RGB float32 EXR channels: {channels}")
    im = bpy.data.images.load(str(path), check_existing=False)
    try:
        w, h = im.size
        require((w, h) == RESOLUTION and im.colorspace_settings.name == "Linear Rec.709",
                f"{label}: unexpected EXR readback colorspace or size")
        px = np.empty(w * h * 4, dtype=np.float32)
        im.pixels.foreach_get(px)
        rgb = px.reshape(h, w, 4)[::-1, :, :3].copy()
        require(np.isfinite(rgb).all(), f"{label}: nonfinite render")
    finally:
        bpy.data.images.remove(im)
    if display:
        scene.render.image_settings.file_format = "PNG"
        scene.render.image_settings.color_depth = "8"
        bpy.data.images["Render Result"].save_render(str(OUT / (label + ".png")), scene=scene)
    return rgb


def image_read(image):
    w, h = image.size
    require(image.packed_file is not None and image.colorspace_settings.name == "Non-Color",
            "unexpected linear managed optics image")
    values = np.empty(w * h * 4, dtype=np.float32)
    image.pixels.foreach_get(values)
    return values.reshape(h, w, 4)


def optics_read(mat, uv, mu):
    tree = mat.node_tree
    bsdf, = [n for n in tree.nodes if n.type == "BSDF_PRINCIPLED"]
    require(len(bsdf.inputs["Alpha"].links) == 1
            and bsdf.inputs["Transmission Weight"].default_value == 0
            and not bsdf.inputs["Transmission Weight"].is_linked,
            "expected a single optical alpha path")
    group = bsdf.inputs["Alpha"].links[0].from_node
    require(group.type == "GROUP" and bsdf.inputs["Alpha"].links[0].from_socket.name == "Opacity",
            "actual managed angular opacity is not linked")
    source, = [n.image for n in group.node_tree.nodes if n.type == "TEX_IMAGE"]
    rgb = sample_repeat_u_clamp_v(image_read(source), uv)[:, :3]
    fallback = group.inputs["Baked Alpha"].links[0].from_node.image
    # Blender marks the base image as sRGB; only its channel-packed alpha is sampled.
    w, h = fallback.size
    pixels = np.empty(w * h * 4, dtype=np.float32)
    fallback.pixels.foreach_get(pixels)
    alpha = sample_repeat_u_clamp_v(pixels.reshape(h, w, 4), uv)[:, 3]
    visibility, invalid = direct_visibility(rgb, alpha, mu,
                                           group.inputs["Fresnel Beta"].default_value,
                                           group.inputs["Min Cosine"].default_value)
    return rgb, alpha, visibility, invalid


def direct_camera_controls(view, scene, lamp, body, stockings, materials, mask, seed,
                           stage="direct", identity=None):
    # A white/black camera gain. Full Principled includes its full camera
    # response; only the isolated Alpha closure is a direct pore control.
    # A zero max-bounce setting does not make the emissive backing camera-ray-only.
    scene.cycles.max_bounces = 0
    scene.cycles.samples = TRANSFER_SPP
    scene.cycles.seed = seed
    lamp.data.energy = 0.0
    require(all(obj.data.energy == 0.0 for obj in scene.objects if obj.type == "LIGHT")
            and scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value == 0.0,
            "direct closure controls require dark world and lamps")
    mat = bpy.data.materials.new("Camera transfer backing")
    mat.use_nodes = True
    mat.cycles.emission_sampling = "NONE"
    tree = mat.node_tree
    tree.nodes.clear()
    emit = tree.nodes.new("ShaderNodeEmission")
    emit.inputs["Color"].default_value = (1, 1, 1, 1)
    tree.links.new(emit.outputs[0], tree.nodes.new("ShaderNodeOutputMaterial").inputs[0])
    body.data.materials[0] = mat
    data = {}
    if identity is not None:
        data["raw_frames"] = {}
    for label, material in (("bare", None), *materials.items()):
        stockings.hide_render = material is None
        if material is not None:
            stockings.data.materials[0] = material
        pair = []
        for strength, background in enumerate(("black", "white")):
            emit.inputs["Strength"].default_value = strength
            note = closure_frame_note(identity, view, seed, stage, label, background) if identity is not None else None
            pair.append(rendered_rgb(scene, f"{view}_{stage}_{seed}_{label}_{background}", note=note))
        data[label] = (pair[1] - pair[0])[mask]
        if identity is not None:
            data["raw_frames"][label] = pair
        require(np.abs(pair[0][mask]).max() <= 1e-6, f"{label}: direct black control leaked")
    # A centre ray does not prove whole-pixel coverage. Mark antialiased
    # partial skin backing separately rather than dividing by dimmer white.
    data["full_backing"] = np.max(np.abs(data["bare"] - 1), axis=1) <= 1e-6
    require(data["full_backing"].mean() >= 0.90, "too many centre rays miss the actual subpixel skin backing")
    print("FULL_LEG_DIRECT_BACKING", seed, int(data["full_backing"].sum()), len(data["full_backing"]), flush=True)
    stockings.hide_render = False
    return data


def visual_controls(view, scene, lamp, target, body, skin, stocking, materials, mask):
    body.data.materials[0] = skin
    scene.cycles.seed = SEED
    scene.cycles.max_bounces = 4
    scene.cycles.samples = BEAUTY_SPP
    results = []
    beauty = {}
    for i, (position, power, size) in enumerate(LIGHTS):
        aim(lamp, position, target)
        lamp.data.energy, lamp.data.size = power, size
        labels = {}
        stocking.hide_render = True
        labels["skin_only"] = rendered_rgb(scene, f"{view}_light_{i}_skin_only", display=True)
        stocking.hide_render = False
        for label, material in materials.items():
            stocking.data.materials[0] = material
            labels[label] = rendered_rgb(scene, f"{view}_light_{i}_{label}", display=True)
            stocking.visible_camera = False
            labels[label + "_shadow"] = rendered_rgb(scene, f"{view}_light_{i}_{label}_shadow")
            stocking.visible_camera = True
            body.hide_render = True
            labels[label + "_yarn"] = rendered_rgb(scene, f"{view}_light_{i}_{label}_yarn")
            body.hide_render = False
        if i == 0:
            stocking.data.materials[0] = materials["legacy"]
            repeated = rendered_rgb(scene, f"{view}_light_0_legacy_restored")
            require(np.array_equal(labels["legacy"], repeated), "material A/B/A did not restore identical RGB")
        beauty[i] = labels
        results.append({key: value[mask] for key, value in labels.items()})
    return beauty, results


def setup_camera(scene, view):
    location, target, size, regions = CAMERAS[view]
    if view == "instep":
        focus = Vector((0.115, -0.10, 0.103))
        location = Vector(location) + focus - Vector(target)
        target = focus
    aim(scene.camera, location, target)
    scene.camera.data.ortho_scale = size
    bpy.context.view_layer.update()
    return {
        "matrix_world": [list(r) for r in scene.camera.matrix_world],
        "ortho_scale_m": size, "resolution": RESOLUTION, "target_m": list(target),
        "exposure": 0, "view_transform": "Standard",
    }, regions


def measure_view(view, scene, lamp, target, body, skin, stocking, materials, snapshot, jacobians,
                 closure_materials=None, native_receipt=None):
    camera_info, regions = setup_camera(scene, view)
    geometry_mask, attrition = registration(scene, body, stocking, snapshot)
    ids = [list(REGIONS_M).index(name) + 1 for name in regions]
    paired = (geometry_mask["paired_skin"] & np.isin(geometry_mask["region"], ids)
              & (geometry_mask["abs_ndotv"] >= 0.12))
    region = geometry_mask["region"][paired]
    uv = geometry_mask["uv"][paired]
    mu = geometry_mask["abs_ndotv"][paired]
    registered = {name + "/" + band: int(g.sum()) for name, band, g in
                  roi_masks(region, np.ones(len(mu), bool), mu, required_regions=regions)}
    print("FULL_LEG_REGISTERED_RAYS", view, json.dumps(registered), flush=True)
    optics = {name: optics_read(mat, uv, mu) for name, mat in materials.items()}
    identity = None
    isolated = None
    if closure_materials is not None:
        identity = closure_capture_identity(sha_file(OUT / "source_chart.npz"), sha_file(OUT / "recipe.rsk.json"),
                                            sha_file(OUT / "binding.json"), native_receipt, camera_info, paired)
    direct = [direct_camera_controls(view, scene, lamp, body, stocking, materials, paired, seed,
                                     identity=identity) for seed in (SEED, REPEAT_SEED)]
    if closure_materials is not None:
        isolated = [direct_camera_controls(view, scene, lamp, body, stocking, closure_materials, paired, seed,
                                           stage="isolated_alpha", identity=identity) for seed in (SEED, REPEAT_SEED)]
        restored = direct_camera_controls(view, scene, lamp, body, stocking, {"refreshed": materials["refreshed"]},
                                          paired, SEED, stage="restored", identity=identity)
        for first, second in zip(direct, isolated, strict=True):
            require(all(np.array_equal(x, y) for x, y in zip(first["raw_frames"]["bare"], second["raw_frames"]["bare"], strict=True)),
                    "isolated closure changed the actual bare backing")
        for state in ("bare", "refreshed"):
            require(all(np.array_equal(x, y) for x, y in zip(direct[0]["raw_frames"][state], restored["raw_frames"][state], strict=True)),
                    "full camera A/B/A did not restore exact RGB")
        for state, material in materials.items():
            check_isolated_closure(material, closure_materials[state], CLOSURE_MATERIAL_NAMES[state])
    beauty_full, beauty = visual_controls(view, scene, lamp, target, body, skin, stocking, materials, paired)
    metric_rows = []
    y_weights = np.array((0.2126, 0.7152, 0.0722))
    light_valid = np.logical_and.reduce([o["skin_only"] @ y_weights > SKIN_MIN_LUMA for o in beauty])
    full_backing = direct[0]["full_backing"] & direct[1]["full_backing"]
    usable = light_valid & full_backing
    seed_proof = {name: independent_seeds(direct[0][name][usable], direct[1][name][usable])
                  for name in materials}
    closure_seed_proof = None if isolated is None else {
        name: independent_seeds(isolated[0][name][usable], isolated[1][name][usable]) for name in materials
    }
    neutral_j, posed_j, metric_delta = jacobians
    for name, band, group in roi_masks(region, usable, mu, required_regions=regions):
        keep = np.flatnonzero(group)
        row = optic_row(name, band, keep, optics, direct, closure_isolation=isolated is not None)
        if isolated is not None:
            closure = closure_measurements(
                {state: optics[state][2][keep] for state in materials},
                {state: [d[state][keep] for d in direct] for state in materials},
                {state: [d[state][keep] for d in isolated] for state in materials},
            )
            require(all(r["isolated_status"] == "within_engineering_tolerance" for r in closure["states"].values()),
                    f"{name}/{band}: isolated Alpha control disagrees with first-hit visibility")
            require(closure["isolated_material_delta_status"] == "within_engineering_tolerance",
                    f"{name}/{band}: isolated material intervention disagrees with first-hit visibility")
            row["closure_isolation"] = closure
        k = geometry_mask["source_face"][paired][keep]
        row.update(
            view_deg=summary(np.degrees(np.arccos(mu[keep]))),
            ray_gap_m=summary(geometry_mask["camera_ray_gap_m"][paired][keep]),
            neutral_nominal_strain=summary(neutral_j[k]), posed_nominal_strain=summary(posed_j[k]),
            relative_change=summary(metric_delta[k]),
            lights=[beauty_row(o, keep, materials) for o in beauty],
        )
        metric_rows.append(row)
    require(sum(r["pixels"] for r in metric_rows) == int(usable.sum()),
            "unexpected filtered region/view cohort")
    for data in direct:
        require(np.max(abs(data["legacy"][usable] - data["refreshed"][usable])) >= 0.02,
                "duplicated native optical responses")
    for o in beauty:
        require(np.max(abs(o["refreshed"][usable] - o["legacy"][usable])) > 0.002,
                "same-geometry material A/B is insensitive to the refresh")
    require(np.max(abs(beauty[0]["skin_only"][usable] - beauty[1]["skin_only"][usable])) > 0.02,
            "independent lighting control failed")
    geometry_mask["measurement_mask"] = paired
    geometry_mask["usable_signal_mask"] = np.zeros_like(paired)
    geometry_mask["usable_signal_mask"][paired] = usable
    np.savez_compressed(OUT / f"ray_address_{view}.npz", **geometry_mask)
    aux = {}
    for name, (rgb, alpha, expected, invalid) in optics.items():
        aux[name + "_measured_coverage_rgb"] = rgb
        aux[name + "_alpha"] = alpha
        aux[name + "_first_hit_visibility"] = expected
        aux[name + "_fallback"] = invalid
        aux[name + "_direct_seed0"] = direct[0][name]
        aux[name + "_direct_seed1"] = direct[1][name]
        if isolated is not None:
            aux[name + "_isolated_alpha_seed0"] = isolated[0][name]
            aux[name + "_isolated_alpha_seed1"] = isolated[1][name]
    np.savez_compressed(OUT / f"measurement_samples_{view}.npz", **aux)
    result = {
        "camera": camera_info, "required_regions": regions, "ray_visibility_counts": attrition,
        "registered_roi_counts": registered, "dim_excluded": int((~light_valid).sum()),
        "partial_backing_excluded": int((~full_backing).sum()),
        "independent_seed_readback": seed_proof, "regions": metric_rows,
    }
    if isolated is not None:
        result["closure_isolation"] = {"source_identity": identity, "independent_seed_readback": closure_seed_proof,
                                       "full_camera_restore_max_rgb": 0}
    return result, beauty_full[0]["refreshed"]


def optic_row(region, band, keep, optics, direct, closure_isolation=False):
    typed = {}
    for name, (rgb, alpha, predicted, invalid) in optics.items():
        measured = direct[0][name][keep]
        repeat = direct[1][name][keep]
        typed[name] = {
            "sampled_coverage_r": summary(rgb[keep, 0]),
            "sampled_residual_b": summary(rgb[keep, 2]),
            "sampled_baked_alpha": summary(alpha[keep]),
            "optics_invalid_fallback_pixels": int(invalid[keep].sum()),
            "analytic_first_hit_visibility": summary(predicted[keep]),
            "measured_camera_visibility_rgb": summary(measured),
            "mean_signed_error_rgb": (measured - predicted[keep, None]).mean(axis=0).tolist(),
            "repeat_mean_delta_rgb": (repeat - measured).mean(axis=0).tolist(),
        }
        absolute_error = max(abs(x) for x in typed[name]["mean_signed_error_rgb"])
        typed[name]["absolute_visibility_status"] = (
            "within_engineering_tolerance" if absolute_error <= ABSOLUTE_VISIBILITY_LIMIT else "unresolved"
        )
        if not closure_isolation:
            require(absolute_error < 0.08, f"{region}/{band}/{name}: gross visibility discrepancy ({absolute_error})")
    l, r = optics["legacy"][2][keep], optics["refreshed"][2][keep]
    delta = [summary(q["refreshed"][keep] - q["legacy"][keep]) for q in direct]
    expected = float((r - l).mean())
    errors = [max(abs(channel - expected) for channel in row["mean"]) for row in delta]
    if not closure_isolation:
        require(max(errors) < INTERVENTION_LIMIT, f"{region}/{band}: repeated material delta disagrees with optical control")
    observed = [float(np.mean(d["mean"])) for d in delta]
    resolved = (min(map(abs, observed)) >= 0.003 and observed[0] * observed[1] > 0
                and expected * observed[0] > 0 and abs(observed[0] - observed[1]) < 0.002)
    return {
        "region": region, "view": band, "pixels": len(keep), "optics": typed,
        "analytic_material_delta": expected, "material_delta_mean_abs_error_rgb_max": max(errors),
        "measured_material_delta_rgb": delta[0], "repeated_material_delta_rgb": delta[1],
        "material_delta_status": "resolved_engineering_effect" if resolved else "unresolved_small_difference",
    }


def beauty_row(rgb, keep, materials):
    bare = rgb["skin_only"][keep]
    return {
        "bare_rgb": summary(bare),
        "combined_minus_bare_rgb": {name: summary(rgb[name][keep] - bare) for name in materials},
        "shadow_only_minus_bare_rgb": {name: summary(rgb[name + "_shadow"][keep] - bare) for name in materials},
        "yarn_only_rgb": {name: summary(rgb[name + "_yarn"][keep]) for name in materials},
        "refreshed_minus_legacy_rgb": summary(rgb["refreshed"][keep] - rgb["legacy"][keep]),
    }


def verify_reopen(scene, lamp, target, stocking, refreshed, expected):
    setup_camera(scene, "whole_leg")
    aim(lamp, LIGHTS[0][0], target)
    lamp.data.energy, lamp.data.size = LIGHTS[0][1:]
    stocking.data.materials[0] = refreshed
    require(all(im.packed_file is not None for im in bpy.data.images if im.source == "FILE"),
            "scene references an unpacked source image")
    packed_path = OUT / "full_leg_strain_snapshot.blend"
    require(bpy.ops.wm.save_as_mainfile(filepath=str(packed_path)) == {"FINISHED"}, "packed scene save failed")
    require(bpy.ops.preferences.addon_disable(module="reachin_stockings") == {"FINISHED"},
            "could not disable addon before reopen")
    require(bpy.ops.wm.open_mainfile(filepath=str(packed_path), load_ui=False) == {"FINISHED"}, "packed scene reopen failed")
    reopened = rendered_rgb(bpy.context.scene, "whole_leg_light_0_refreshed_packed_reopen")
    require(np.array_equal(reopened, expected), "packed reopened RGB differs")
    return packed_path


def main():
    OUT.mkdir(parents=True, exist_ok=False)
    (body, arm, semantic, manifest), _ = reference()
    # Deterministic authored motion of the actual reference mesh, not a mocap
    # source, physical cloth solve, or spatially uniform stretch override.
    basis = body.data.shape_keys.reference_key
    pulse = body.data.shape_keys.key_blocks["pulse"]
    from math import exp
    for v, original in zip(pulse.data, basis.data, strict=True):
        v.co = original.co
        x, _, z = original.co
        if x > 0:
            v.co.z += 0.018 * exp(-((z - 0.48) / 0.15) ** 2) + 0.006 * exp(-((z - 0.17) / 0.08) ** 2)
    os.environ.pop("REACHIN_FFI_LIB", None)
    addon = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    require(bpy.ops.preferences.addon_install(filepath=str(addon), overwrite=True) == {"FINISHED"}, "installation failed")
    require(bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}, "enable failed")
    from reachin_stockings import abi, native_attachment, pose_optics
    _, loaded, _ = abi.load_library()
    require(sha_file(loaded) == sha_file(LIB), "loaded unexpected FFI library")
    scene, lamp, skin, target = make_scene(body)
    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_bytes())
    recipe["silhouette"].update(cut_type="thigh_high", s_end=0.62, open_toe=True, thigh_squish=0.0)
    recipe["export"].update(macro_resolution=256, micro_resolution=64, fit_basis="target_neutral",
                            optics_v1=True, export_lods=False, export_body_squish_morph=False)
    recipe_path = OUT / "recipe.rsk.json"
    recipe_path.write_text(json.dumps(recipe), encoding="utf-8")
    binding = OUT / "binding.json"
    binding.write_text(json.dumps(dict(schema=native_attachment.MANIFEST_SCHEMA, semantic=semantic, rig=manifest)), encoding="utf-8")
    bpy.ops.object.select_all(action="DESELECT")
    body.select_set(True)
    arm.select_set(True)
    beyond = OUT / "unsupported_shared_cut.rsk.json"
    beyond_recipe = {**recipe, "silhouette": {**recipe["silhouette"], "s_end": 0.64}}
    beyond.write_text(json.dumps(beyond_recipe), encoding="utf-8")
    require(bpy.ops.reachin.load_recipe_json(filepath=str(beyond)) == {"FINISHED"}, "negative recipe import failed")
    refuse(binding, "LEFT", "shared or unresolved source triangle", (body, arm))
    require(bpy.ops.reachin.load_recipe_json(filepath=str(recipe_path)) == {"FINISHED"}, "recipe refused")
    require(bpy.ops.reachin.attach_native_stocking(filepath=str(binding), side="LEFT") == {"FINISHED"}, "attachment refused")
    stocking, = [o for o in scene.objects if o.get(native_attachment.ATTACHMENT_PROP)]
    bpy.ops.object.select_all(action="DESELECT")
    stocking.select_set(True)
    bpy.context.view_layer.objects.active = stocking
    neutral_fit = fit_proxy(body, stocking)
    pulse.value = 0.85
    bpy.context.view_layer.update()
    posed_fit = fit_proxy(body, stocking)
    _, _, legacy, _, snapshot = pose_optics._validated(bpy.context, stocking)
    require(neutral_fit == posed_fit == {"triangle_pairs": 0, "vertices_inside_gt_0.15mm": 0},
            "fixture showed intersecting/deep fit proxy samples")
    triangles = np.asarray(snapshot["indices"], dtype=np.int32).reshape(-1, 3)
    neutral = np.asarray(snapshot["neutral_positions"], dtype=np.float32)
    posed = np.asarray(snapshot["posed_positions"], dtype=np.float32)
    chart = np.asarray(snapshot["uvs"], dtype=np.float32)
    scale = np.array((recipe["industrial"]["relaxed_circumference_mm"] / 1000,
                      recipe["industrial"]["relaxed_length_mm"] / 1000 / (0.62 - 0.065)), dtype=np.float32)
    neutral_j = face_metrics(neutral[triangles], chart[triangles], scale)
    posed_j = face_metrics(posed[triangles], chart[triangles], scale)
    metric_delta = relative_metrics(neutral_j, posed_j)
    require(bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}, "live native snapshot failed")
    refreshed = stocking.data.materials[0]
    _, _, _, _, after = pose_optics._validated(bpy.context, stocking)
    require(after == snapshot and refreshed != legacy, "refresh mutated geometry or no independent material")
    receipt = json.loads(stocking[pose_optics.RECEIPT])
    for j, name in enumerate(("hoop_ratio", "axial_ratio", "area_ratio", "shear_delta")):
        require(np.max(abs(np.asarray(receipt["metrics"][name]) -
                           [metric_delta[:, j].min(), metric_delta[:, j].max()])) < 2e-4,
                f"independent chart Jacobian differs for {name}")
    require(receipt["changed_texels"]["base_alpha"] > 0
            and receipt["changed_texels"]["optics_v1"] > 0
            and receipt["changed_texels"]["base_rgb"] == 0, "unexpected authored material channel changes")
    materials = {"legacy": legacy, "refreshed": refreshed}
    closure_materials = ({state: make_isolated_closure(mat, CLOSURE_MATERIAL_NAMES[state])
                          for state, mat in materials.items()} if ISOLATE_CLOSURE else None)
    np.savez_compressed(OUT / "source_chart.npz", source_faces=triangles, neutral_positions_m=neutral,
                        posed_positions_m=posed, uv=chart, neutral_metric=neutral_j, posed_metric=posed_j)
    reports = {}
    packed_expected = None
    for view in CAMERAS:
        reports[view], reopened_candidate = measure_view(
            view, scene, lamp, target, body, skin, stocking, materials, snapshot,
            (neutral_j, posed_j, metric_delta), closure_materials=closure_materials, native_receipt=receipt,
        )
        if view == "whole_leg":
            packed_expected = reopened_candidate
    rows = [row for report in reports.values() for row in report["regions"]]
    require(len(rows) == len(REGIONS_M) * len(BANDS), "missing region/view measurement")
    if ISOLATE_CLOSURE:
        print("FULL_LEG_ISOLATED_GRADIENT", json.dumps(isolated_gradient_proof(rows)), flush=True)
    else:
        require(len({r["region"] for r in rows if r["material_delta_status"] == "resolved_engineering_effect"}) >= 2,
                "no resolved transfer gradient across distinct regions")
        require(max(abs(r["measured_material_delta_rgb"]["mean"][0]) for r in rows) > 0.009
                and max(abs(r["repeated_material_delta_rgb"]["mean"][0]) for r in rows) > 0.009,
                "no resolved optical delta across both seeds in any registered ROI")
    packed_path = verify_reopen(scene, lamp, target, stocking, refreshed, packed_expected)
    report = {
        "schema": "reachin-blender-full-leg-strain.v2" if ISOLATE_CLOSURE else "reachin-blender-full-leg-strain.v1",
        "scope": "native Standard left LOD0 open toe, instep through lower thigh; static engineering diagnostic",
        "blender": bpy.app.version_string, "color": "scene-linear Rec.709", "image_origin": "top-left",
        "base_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "harness_sha256": sha_file(Path(__file__)), "bridge_sha256": sha_file(BRIDGE), "ffi_sha256": sha_file(LIB),
        "recipe_sha256": sha_file(recipe_path), "binding_sha256": sha_file(binding),
        "evaluated_positions_sha256": sha_array(posed), "neutral_positions_sha256": sha_array(neutral),
        "lighting": [{"position_m": pos, "target_m": target, "power_W": power, "disk_diameter_m": size}
                     for pos, power, size in LIGHTS],
        "sample_settings": {"beauty_spp": BEAUTY_SPP, "direct_spp": TRANSFER_SPP,
                            "seeds": [SEED, REPEAT_SEED], "pixel_filter": ["BOX", 1.0]},
        "skin_linear_rgb": SKIN, "roi_neutral_z_m": REGIONS_M, "view_abs_ndotv_bands": BANDS,
        "relaxed_chart_metres_per_uv": scale.tolist(), "metric_columns": ["hoop", "axial", "area", "cosine_shear"],
        "pose_recipe": {"kind": "authored_axial_gaussians_on_CC0_body", "centre_height_m": [0.48, 0.17],
                        "width_m": [0.15, 0.08], "amplitude_m": [0.018, 0.006], "shape_weight": 0.85},
        "native_pose_optics_receipt": receipt, "unsupported_shared_cut_atomically_rejected": True,
        "visibility_limits": {"absolute_mean_bias": ABSOLUTE_VISIBILITY_LIMIT,
                              "paired_intervention_max_mean_error": INTERVENTION_LIMIT},
        "fit_proxy": {"neutral": neutral_fit, "posed": posed_fit, "not_contact_or_intersection_certificate": True},
        "geometry_unchanged_by_refresh": True, "legacy_beauty_restore_max_rgb": 0,
        "addon_disabled_packed_reopen_max_rgb": 0, "packed_scene_sha256": sha_file(packed_path),
        "outputs": {p.name: sha_file(p) for p in sorted(OUT.iterdir()) if p.suffix in (".npz", ".png", ".exr")},
        "camera_views": reports,
    }
    if ISOLATE_CLOSURE:
        report["closure_protocol"] = {
            "id": CLOSURE_PROTOCOL, "materials": CLOSURE_MATERIAL_NAMES,
            "neutral_backing": "black_or_unit_white_emission_no_sampling",
            "alpha_closure": "native_Opacity_mixes_white_Transparent_and_black_Diffuse",
            "scene_controls": {"world_energy": 0, "lamp_energy": 0, "max_bounces": 0},
            "full_camera_response_is_not_direct_transmittance": True,
        }
    out = OUT / "full_leg_strain_receipt.json"
    out.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")
    print("BLENDER53_FULL_LEG_STRAIN_PASS", json.dumps({
        "vertices": len(neutral), "faces": len(triangles), "cohorts": len(rows),
        "cohort_pixels": sum(r["pixels"] for r in rows), "least_cohort_pixels": min(r["pixels"] for r in rows),
        "relative_area": receipt["metrics"]["area_ratio"], "changed_alpha": receipt["changed_texels"]["base_alpha"],
        "receipt_sha256": sha_file(out),
    }), flush=True)


if __name__ == "__main__":
    main()
