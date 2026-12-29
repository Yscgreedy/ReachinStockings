"""Capture actual Blender 5.3 OpticsV1 on a curve, without an ABI build."""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import math
import subprocess
import sys
from pathlib import Path

import bpy
from mathutils import Vector

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import render_optical_coupon_blender as coupon
from curved_optics_fixture import (
    AXES, HALF_ROI, RESOLUTION, SCHEMA, SHAPES, capture_plan, case_id,
    LONGITUDE_SEGMENTS, SPHERE_LATITUDE_SEGMENTS, HALF_LATITUDE_DEG,
    measure_row, needs_glossy, projection, settings, source_hashes, scene_stamp,
)
from grazing_fixture import SAMPLES

HALF_LATITUDE = math.radians(HALF_LATITUDE_DEG)


def surface(scene, radius, shape, axis, rear):
    # Half cylinder / half sphere belt with opposite orientation normals on
    # the rear surface. Use exact analytical vertex normals, not faceted quads.
    begin = math.pi / 2 if rear else -math.pi / 2
    count = LONGITUDE_SEGMENTS // 2
    lengths = SPHERE_LATITUDE_SEGMENTS if shape == "sphere_band" else 1
    stride = count + 1
    vertices, normals, uvs, faces = [], [], [], []
    for j in range(lengths+1):
        for i in range(stride):
            t = begin + math.pi*i/count
            if shape == "sphere_band":
                p = HALF_LATITUDE*(2*j/lengths - 1)
                x, y, z = math.cos(p)*math.sin(t), math.sin(p), math.cos(p)*math.cos(t)
                vertices.append((radius*x, radius*y, radius*z))
                normals.append((x,y,z))
            else:
                x, z = math.sin(t), math.cos(t)
                vertices.append((radius*x, 0.44*(j-0.5), radius*z))
                normals.append((x,0,z))
            uv = ((t+math.pi/2)/math.tau, j/lengths)
            uvs.append(uv if axis == "u" else uv[::-1])
    for j in range(lengths):
        for i in range(count):
            k = j*stride+i
            faces.append((k,k+1,k+1+stride,k+stride))
    obj = coupon.mesh_object(scene, f"{shape} {axis} {'rear' if rear else 'front'}", vertices, faces)
    layer = obj.data.uv_layers.new(name="UVMap")
    for loop, uv in zip(obj.data.loops, layer.data):
        uv.uv = uvs[loop.vertex_index]
    obj.data.polygons.foreach_set("use_smooth", [True]*len(faces))
    obj.data.normals_split_custom_set_from_vertices(normals)
    obj.hide_render = True
    return obj


def readback(path, *, weighted=False):
    return coupon.rgb(path, HALF_ROI, weighted=weighted,
                      expected_size=(RESOLUTION, RESOLUTION))


def project_scene(camera, lamp, card, f, radius, theta, light_mode, light):
    angle = math.radians(theta)
    n = Vector((math.sin(angle), 0, math.cos(angle)))
    center = radius*n
    x, width = projection(radius, theta)
    camera.location = (x, 0, f["camera_distance_m"])
    camera.rotation_euler = (0, 0, 0)
    camera.data.ortho_scale = width
    card.location, card.rotation_euler = center, (0, angle, 0)
    if light_mode == "fixed":
        coupon.locate(lamp, light, 0, f["light_distance_m"])
    else:
        lamp.location = center + coupon.direction(theta+light, 0)*f["light_distance_m"]
        lamp.rotation_euler = (center-lamp.location).to_track_quat("-Z", "Y").to_euler()
    return center, width


def _exact_renderer_source():
    # Working-tree digests are recorded separately; no remote lookup.
    git = lambda ref: subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", ref], text=True).strip()
    return {
        "git_commit": git("HEAD"), "git_tree": git("HEAD^{tree}"),
        **source_hashes(),
    }


def run(out, samples, seed, threads):
    if bpy.app.version[:2] != (5, 3):
        raise ValueError("capture requires exact Blender 5.3 family")
    if not 32 <= samples <= 2048 or not 0 <= seed <= 65535 or not 1 <= threads <= 16:
        raise ValueError("invalid spp, seed or thread limit")
    out.mkdir(parents=True, exist_ok=False)
    f, radius, digest = settings()
    provenance = {"fixture_sha256":digest,"seed":seed,"samples":samples,**_exact_renderer_source()}
    f["resolution"] = RESOLUTION
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sys.path.insert(0, str(ROOT/"plugins/blender"))
    if "FINISHED" not in bpy.ops.preferences.addon_enable(module="reachin_stockings"):
        raise RuntimeError("could not enable actual Reachin plugin")
    from reachin_stockings import materials

    scene, camera, lamp = coupon.setup(f, seed, samples)
    scene.render.threads = threads
    scene.render.image_settings.exr_codec = "ZIP"
    # Small, fixed box filter: orthographic central ROI is far from mesh edges.
    scene.cycles.pixel_filter_type = "BOX"
    scene.cycles.filter_width = 1.0
    writer, item, weighted = coupon.enable_glossy_pass(scene, out)
    if (
        bpy.data.colorspace.working_space_interop_id != "lin_rec709_scene"
        or item.format.linear_colorspace_settings.name != "Linear Rec.709"
        or scene.render.image_settings.linear_colorspace_settings.name != "Linear Rec.709"
    ):
        raise ValueError("expected verified scene-linear Rec.709 configuration")
    camera.location = (0, 0, f["camera_distance_m"])
    camera.rotation_euler = (0,0,0)
    lamp.location = (0,0,f["light_distance_m"])
    lamp.rotation_euler = (0,0,0)
    compositor_proof = coupon.verify_multiply(scene, writer, weighted, HALF_ROI)

    mats, mat_caps = {}, {}
    names = sorted({c[5] for c in capture_plan()})
    for sample in names:
        data = copy.deepcopy(f)
        scene_mat = data["synthetic_material"]
        scene_mat["optics_rgb8"] = SAMPLES["coupon" if sample.startswith("main") else sample]
        mat_params = scene_mat["openpbr"]
        if sample.startswith("main"):
            mat_params.update(coat_weight=0.0, fuzz_weight=0.0)
        if sample in ("main-zero", "main-zero-unit-ior"):
            mat_params["specular_weight"] = 0.0
        if sample == "main-zero-unit-ior":
            mat_params["specular_ior"] = 1.0
        mat, caps, _ = coupon.synthetic_stocking(scene, materials, data)
        if caps["optics_mode"] != "optics_v1":
            raise RuntimeError(caps)
        mat.name = f"Curved Optics {sample}"
        mats[sample] = mat
        bsdf = next(node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED")
        mat_caps[sample] = {
            "optics_rgb8": scene_mat["optics_rgb8"],
            "alpha_source": bsdf.inputs["Alpha"].links[0].from_node.label,
            "specular_ior": bsdf.inputs["IOR"].default_value,
            "specular_ior_level": bsdf.inputs["Specular IOR Level"].default_value,
            "transmission_weight": bsdf.inputs["Transmission Weight"].default_value,
            "coat_weight": bsdf.inputs["Coat Weight"].default_value,
            "sheen_weight": bsdf.inputs["Sheen Weight"].default_value,
            "anisotropy": bsdf.inputs["Anisotropic"].default_value,
        }
    shells = {(s,a,r): surface(scene,radius,s,a,r) for s in SHAPES for a in AXES for r in (False,True)}
    for obj in shells.values():
        obj.data.materials.append(mats["coupon"])
    card = coupon.plane(scene, "18 percent linear reference", 1, 0)
    gray, diffuse = coupon.node_material("Reference diffuse", "ShaderNodeBsdfDiffuse")
    diffuse.inputs["Color"].default_value = (f["reference_gray_albedo_linear"],)*3 + (1,)
    card.data.materials.append(gray)

    backdrop = coupon.plane(scene, "Paired camera-only plate", 4, f["backplane_z_m"])
    plate, source = coupon.node_material("Camera-only emission", "ShaderNodeEmission")
    backdrop.data.materials.append(plate)
    plate.cycles.emission_sampling = "NONE"
    for kind in ("diffuse","glossy","transmission","volume_scatter","shadow"):
        setattr(backdrop, "visible_"+kind, False)
    cache, rows = {}, {}
    last_visible = []
    plan = capture_plan()
    for case in plan:
        shape, axis, theta, mode, light, sample, layers = case
        key = case_id(case)
        center, width = project_scene(camera, lamp, card, f, radius, theta, mode, light)
        front, rear = (shells[(shape,axis,r)] for r in (False,True))
        front.data.materials[0] = rear.data.materials[0] = mats[sample]
        folder = out/key
        folder.mkdir()
        writer.directory = str(folder)
        raw = {
            "files": {},
            "projection": {
                "camera_m": list(camera.location), "sample_center_m": list(center),
                "ortho_width_m": width, "light_m": list(lamp.location),
                "gray_card_normal": [math.sin(math.radians(theta)),0,math.cos(math.radians(theta))],
            },
        }
        for channel in ("bare_black", "bare_white", "gray", "black", "white"):
            shared = channel not in ("black","white")
            plate_key = (theta,mode,light,channel)
            if shared and plate_key in cache:
                raw[channel], raw["files"][channel] = cache[plate_key]
                continue
            for obj in last_visible:
                obj.hide_render = True
            last_visible = [] if shared else [front] if layers==1 else [front,rear]
            for obj in last_visible:
                obj.hide_render = False
            card.hide_render = channel != "gray"
            source.inputs["Strength"].default_value = float(channel in ("white","bare_white"))
            writer.mute = channel != "black" or not needs_glossy(case)
            path = folder/(channel+".exr")
            scene.render.filepath = str(path)
            scene.name = scene_stamp(provenance,key,channel)
            if "FINISHED" not in bpy.ops.render.render(write_still=True):
                raise RuntimeError(f"{key}/{channel}: render failed")
            raw[channel] = readback(path)
            raw["files"][channel] = {
                "path": str(path.relative_to(out)), "sha256": coupon.get_digest(path)
            }
            if shared:
                cache[plate_key] = raw[channel], raw["files"][channel]
            if not writer.mute:
                (path,) = folder.glob("glossy_direct_black_*.exr")
                raw["glossy_direct_black"] = readback(path, weighted=True)
                raw["files"]["glossy_direct_black"] = {
                    "path":str(path.relative_to(out)), "sha256":coupon.get_digest(path),
                }
        measure_row(raw,key,reflect=needs_glossy(case))
        rows[key] = raw
        print("CURVED_CAPTURE", key, flush=True)
    receipt = {
        "schema": SCHEMA, "fixture_sha256": digest, "host": "blender_cycles_cpu",
        "blender_version": bpy.app.version_string, "color_encoding": "scene_linear_rec709",
        "exposure": scene.view_settings.exposure, "samples": samples, "seed": seed,
        "resolution": [RESOLUTION]*2, "center_roi_half_width_px": HALF_ROI,
        "geometry": {
            "radius_m":radius, "full_longitude_segments":LONGITUDE_SEGMENTS,
            "sphere_latitude_segments":SPHERE_LATITUDE_SEGMENTS,
            "sphere_half_latitude_deg":math.degrees(HALF_LATITUDE),
            "curves": {obj.name: [len(obj.data.vertices),len(obj.data.polygons)] for obj in shells.values()},
        },
        "materials": mat_caps, "multiply_control": compositor_proof,
        "light": {
            "shape": lamp.data.shape, "power_w":lamp.data.energy,
            "side_m":lamp.data.size, "reference_distance_m": f["light_distance_m"],
        },
        **provenance, "rows": rows,
    }
    (out/"cycles.json").write_text(json.dumps(receipt, allow_nan=False, indent=2)+"\n",encoding="utf-8")
    print("CURVED_CAPTURE_COMPLETE", len(rows), seed, samples, flush=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out",type=Path,required=True)
    p.add_argument("--samples",type=int,default=64)
    p.add_argument("--seed",type=int,required=True)
    p.add_argument("--threads",type=int,default=2)
    args=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    run(args.out.resolve(),args.samples,args.seed,args.threads)


if __name__ == "__main__":
    main()
