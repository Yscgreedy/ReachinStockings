"""Capture paired scene-linear response of frozen optical coupons in Blender Cycles."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys

import bpy
from mathutils import Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from measure_optical_coupon import CAPTURES, ROOT, SCHEMA, load_fixture, measure


def get_digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def mesh_object(scene, name, vertices, faces):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    return obj


def plane(scene, name, side, z):
    h = side / 2
    return mesh_object(scene, name, [(-h, -h, z), (h, -h, z), (h, h, z), (-h, h, z)], [(0,1,2,3)])


def assign_uv(obj, f, coords):
    layer = obj.data.uv_layers.new(name="UVMap")
    u, v = f["fixture_uv_center_bottom_left"]
    s = f["fixture_uv_half_span"]
    for i, (x, y) in enumerate(coords):
        layer.data[i].uv = (u + s*x, v + s*y)


def create_shapes(scene, f, material):
    side, radius, n = f["flat_side_m"], f["curved_radius_m"], f["curved_segments"]
    flat = plane(scene, "Plane coupon", side, 0.0)
    second = plane(scene, "Plane layer 2", side, -f["layer_separation_m"])
    for obj in (flat, second):
        assign_uv(obj, f, [(-1,-1),(1,-1),(1,1),(-1,1)])
    # The open-ended tube has two shells along a central ray; the curved fixtures
    # do not pretend to measure a single slab at one well-defined angle.
    vertices = [(radius*math.sin(theta), y, radius*math.cos(theta))
                for y in (-side/2, side/2)
                for theta in ((i/n*math.tau-math.pi) for i in range(n))]
    faces = [(i,(i+1)%n,n+(i+1)%n,n+i) for i in range(n)]
    tube = mesh_object(scene, "Tube coupon", vertices, faces)
    coords = [(2*a/n-1,b) for i in range(n)
              for a,b in ((i,-1),(i+1,-1),(i+1,1),(i,1))]
    assign_uv(tube, f, coords)
    bpy.ops.mesh.primitive_uv_sphere_add(segments=n, ring_count=n//2, radius=radius)
    sphere = bpy.context.object
    sphere.name = "Sphere coupon"
    uv = sphere.data.uv_layers.active
    uv.name = "UVMap"
    u, v = f["fixture_uv_center_bottom_left"]
    s = f["fixture_uv_half_span"]
    for loop in uv.data:
        x, y = loop.uv
        loop.uv = (u+s*(2*x-1),v+s*(2*y-1))
    for obj in (tube, sphere):
        obj.data.polygons.foreach_set("use_smooth", [True]*len(obj.data.polygons))
    for obj in (flat, second, tube, sphere):
        obj.data.materials.append(material)
    return {"plane": flat, "cylinder": tube, "sphere": sphere}, second


def direction(angle, azimuth):
    a, p = math.radians(angle), math.radians(azimuth)
    return Vector((math.sin(a)*math.cos(p),math.sin(a)*math.sin(p),math.cos(a)))


def locate(obj, angle, azimuth, distance):
    obj.location = direction(angle, azimuth)*distance
    obj.rotation_euler = (-obj.location).to_track_quat("-Z","Y").to_euler()


def node_material(name, shader):
    material = bpy.data.materials.new(name)
    if material.node_tree is None:
        material.use_nodes = True
    nodes = material.node_tree.nodes
    nodes.clear()
    source = nodes.new(shader)
    output = nodes.new("ShaderNodeOutputMaterial")
    material.node_tree.links.new(source.outputs[0], output.inputs["Surface"])
    return material, source


def setup(f, seed, samples):
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("Black fixture environment")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.0
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.seed = seed
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_denoising = False
    scene.cycles.max_bounces = 2
    scene.cycles.transparent_max_bounces = 8
    scene.cycles.diffuse_bounces = 0
    scene.cycles.glossy_bounces = 0
    scene.render.film_transparent = False
    scene.render.resolution_x = scene.render.resolution_y = f["resolution"]
    scene.render.resolution_percentage = 100
    scene.view_settings.view_transform = "Raw"
    scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.threads_mode = "FIXED"
    scene.render.threads = 1
    cam = bpy.data.objects.new("Coupon Camera", bpy.data.cameras.new("Coupon Camera"))
    scene.collection.objects.link(cam)
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = f["ortho_width_m"]
    scene.camera = cam
    light = bpy.data.objects.new("Coupon Light", bpy.data.lights.new("Coupon Light", "AREA"))
    light.data.shape = "SQUARE"
    light.data.energy = f["blender_light_power_w"]
    light.data.size = f["light_side_m"]
    scene.collection.objects.link(light)
    return scene, cam, light


def synthetic_stocking(scene, materials, f):
    # Deterministic RGB8 fixture, not an asset extracted from a real photograph.
    fixture = f["synthetic_material"]["openpbr"]
    optics = f["synthetic_material"]["optics_rgb8"]
    n = 256
    opt = {"width":n,"height":n,"channels":3,"color_space":0,"bytes":bytes(optics)*n*n}
    info = {"result_flags":materials._OPTICS_V1_FLAG,
            "texture_resolution":n,"optics_v1_width":n,"optics_v1_height":n}
    stub = plane(scene,"Fixture material owner",1,0)
    stub.hide_render = True
    _, caps = materials.build_or_update_stocking_material(
        stub, fixture, info, {"optics_v1":opt}, normal_is_dx=False
    )
    return stub.data.materials[0], {**caps, "optics_v1_input": "synthetic_fixture_not_abi"}, None


def stocking_material(lib, repo_recipe, f):
    from reachin_stockings import materials
    if lib is None:
        return synthetic_stocking(bpy.context.scene, materials, f)
    from reachin_stockings import abi
    _, path, info = abi.load_library(str(lib))
    if path.resolve() != Path(os.environ["REACHIN_FFI_LIB"]).resolve():
        raise RuntimeError(f"unexpected ABI binary: {path}")
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    if "FINISHED" not in bpy.ops.reachin.load_recipe_json(filepath=str(repo_recipe)):
        raise RuntimeError("native recipe load failed")
    settings.use_exact_recipe_json = True
    settings.rebuild_material = True
    if "FINISHED" not in bpy.ops.reachin.generate_stocking():
        raise RuntimeError("native asset generation failed")
    stocking = settings.generated_bundled_object
    for obj in bpy.context.scene.objects:
        obj.hide_render = True
    mat = stocking.data.materials[0]
    if not mat.get("reachin_managed"):
        raise RuntimeError("expected generated managed native material")
    effective = stocking.reachin_stockings.recipe_json
    if json.loads(effective) != json.loads(repo_recipe.read_text(encoding="utf-8")):
        raise RuntimeError("effective native recipe differs from frozen fixture")
    native = {
        "effective_recipe_sha256": hashlib.sha256(effective.encode("utf-8")).hexdigest(),
        "actual_library_sha256": get_digest(path),
        "vertex_count": len(stocking.data.vertices),
        "polygon_count": len(stocking.data.polygons),
        "abi_info": {k:v for k,v in info.items() if k!="path"},
    }
    if min(native["vertex_count"],native["polygon_count"]) <= 0:
        raise RuntimeError("native generated mesh is empty")
    return mat, json.loads(mat["reachin_optics_capabilities"]), native


def enable_glossy_pass(scene, base_path):
    scene.view_layers[0].use_pass_glossy_direct = True
    scene.view_layers[0].use_pass_glossy_color = True
    # Blender 5.x moved compositor state and File Output slots to a node-group
    # interface. Keep the legacy route for the supported 4.x builds.
    modern = not hasattr(scene, "node_tree")
    if modern:
        tree = bpy.data.node_groups.new("Reachin Coupon Compositor", "CompositorNodeTree")
        tree.interface.new_socket(name="Image", in_out="OUTPUT", socket_type="NodeSocketColor")
        scene.compositing_node_group = tree
        composite = tree.nodes.new("NodeGroupOutput")
    else:
        scene.use_nodes = True
        tree = scene.node_tree
        tree.nodes.clear()
        composite = tree.nodes.new("CompositorNodeComposite")
    layers = tree.nodes.new("CompositorNodeRLayers")
    tree.links.new(layers.outputs["Image"], composite.inputs["Image"])
    writer = tree.nodes.new("CompositorNodeOutputFile")
    if modern:
        writer.directory = str(base_path)
        writer.file_name = "glossy_direct_black_"
        while len(writer.file_output_items):
            writer.file_output_items.remove(writer.file_output_items[0])
        writer.file_output_items.new("RGBA", "direct")
        writer.save_as_render = False
    else:
        writer.base_path = str(base_path)
    writer.format.file_format = "OPEN_EXR"
    writer.format.color_depth = "32"
    writer.format.color_mode = "RGB"
    # Cycles' direct pass is de-colored; reapply the per-pixel shader weight
    # before measuring it. Averaging each pass before multiplication is wrong.
    weighted = tree.nodes.new("CompositorNodeMixRGB")
    weighted.blend_type = "MULTIPLY"
    weighted.inputs[0].default_value = 1.0
    weighted.use_clamp = False
    tree.links.new(layers.outputs["GlossDir"], weighted.inputs[1])
    tree.links.new(layers.outputs["GlossCol"], weighted.inputs[2])
    tree.links.new(weighted.outputs[0], writer.inputs[0])
    return writer, modern


def rgb(path, extent):
    img = bpy.data.images.load(str(path), check_existing=False)
    try:
        w,h = img.size
        pixels = list(img.pixels)
        ids = [4*(y*w+x) for y in range(h//2-extent,h//2+extent)
               for x in range(w//2-extent,w//2+extent)]
        return [sum(pixels[i+k] for i in ids)/len(ids) for k in range(3)]
    finally:
        bpy.data.images.remove(img)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib",type=Path,help="Exact ABI library; absent selects synthetic constants")
    parser.add_argument("--out",type=Path,required=True)
    parser.add_argument("--samples",type=int,default=32)
    parser.add_argument("--seed",type=int,default=1)
    args = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    if not 1 <= args.samples <= 2048 or not 0 <= args.seed <= 65535:
        parser.error("samples must be in [1,2048]; seed in [0,65535]")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    scene_data, cases, digest = load_fixture()
    recipe = ROOT / scene_data["recipe"]

    bpy.ops.wm.read_factory_settings(use_empty=True)
    sys.path.insert(0,str(ROOT/"plugins"/"blender"))
    if args.lib:
        os.environ["REACHIN_FFI_LIB"] = str(args.lib.resolve(strict=True))
    bpy.ops.preferences.addon_enable(module="reachin_stockings")
    mat, caps, native = stocking_material(args.lib, recipe, scene_data)
    if caps["optics_mode"] != "optics_v1":
        raise RuntimeError(f"unexpected optical fallback: {caps}")
    f = scene_data
    scene, cam, light = setup(f,args.seed,args.samples)
    shapes, rear = create_shapes(scene,f,mat)
    card = plane(scene,"Gray card",f["flat_side_m"],0.)
    cardmat,diffuse = node_material("18% linear diffuse","ShaderNodeBsdfDiffuse")
    gray = f["reference_gray_albedo_linear"]
    diffuse.inputs["Color"].default_value = (gray,gray,gray,1)
    card.data.materials.append(cardmat)
    backdrop = plane(scene,"Isolated emissive backdrop",20.,f["backplane_z_m"])
    background,emission = node_material("Camera-only emission","ShaderNodeEmission")
    backdrop.data.materials.append(background)
    background.cycles.emission_sampling = "NONE"
    backdrop.visible_camera = True
    for kind in ("diffuse","glossy","transmission","volume_scatter","shadow"):
        setattr(backdrop,"visible_"+kind,False)
    writer, modern = enable_glossy_pass(scene,out)
    probes = []
    for key, series in cases.items():
        name, angle = key
        view_angle = angle if series["sweep"] == "view" else series["fixed_angle_deg"]
        light_angle = angle if series["sweep"] == "light" else series["fixed_angle_deg"]
        locate(cam,view_angle,series["azimuth_deg"],f["camera_distance_m"])
        locate(light,light_angle,series["azimuth_deg"],f["light_distance_m"])
        row = {"series":name, "angle_deg":angle, "camera_m":list(cam.location),
               "light_m":list(light.location), "capture_files":{}}
        case_path = out / f"{name}_{angle:+04}"
        case_path.mkdir()
        if modern:
            writer.directory = str(case_path)
        else:
            writer.base_path = str(case_path)
        for capture in CAPTURES:
            for label, obj in shapes.items():
                obj.hide_render = capture not in ("black","white") or label != series["shape"]
            rear.hide_render = capture not in ("black","white") or series["layers"] != 2
            card.hide_render = capture != "gray"
            emission.inputs["Strength"].default_value = float(capture in ("white","bare_white"))
            filename = case_path / (capture + ".exr")
            scene.render.filepath = str(filename)
            writer.mute = capture != "black"
            if not writer.mute and not modern:
                writer.file_slots[0].path = "glossy_direct_black_"
            bpy.ops.render.render(write_still=True)
            row[capture] = rgb(filename,f["center_roi_half_width_px"])
            row["capture_files"][capture] = str(filename.relative_to(out))
            if capture == "black":
                # Each case has a new directory; the prefix is reserved for
                # this one float pass. Blender versions format frame and item
                # name differently; require exactly one emitted file.
                candidates = sorted(case_path.glob("glossy_direct_black_*.exr"))
                if len(candidates) != 1:
                    raise RuntimeError(f"expected one weighted glossy EXR for {key}: {candidates}")
                gloss_path = candidates[0]
                row["glossy_direct_black"] = rgb(gloss_path,f["center_roi_half_width_px"])
                row["capture_files"]["glossy_direct_black"] = str(gloss_path.relative_to(out))
        measure(row,key)
        probes.append(row)
    report = {
        "schema": SCHEMA, "scene_sha256":digest, "host":"blender_cycles", "seed":args.seed,
        "color_encoding":"scene_linear_rec709", "display_transform_applied":False,
        "provenance":{
            "renderer":"Cycles", "version":bpy.app.version_string, "device":"CPU",
            "source_commit":subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip(),
            "source_tree":subprocess.check_output(["git","rev-parse","HEAD^{tree}"],cwd=ROOT,text=True).strip(),
            "exposure":"Raw EXR; exposure=0; gamma=1; no display transform",
            "source_kind":"native_plugin_bundled_recipe" if args.lib else "synthetic_constants_production_nodes",
            "capture_adapter_sha256":get_digest(Path(__file__)),
            "source_tracked_dirty":bool(subprocess.check_output(
                ["git","status","--short","--untracked-files=no"],cwd=ROOT,text=True).strip()),
            "native_binary_sha256":get_digest(args.lib) if args.lib else None,
            "recipe_sha256":get_digest(recipe) if args.lib else None,
            "native_generation_receipt":native,
            "samples":args.samples, "capabilities":caps,
        }, "cases":probes
    }
    (out/"observations.json").write_text(json.dumps(report,indent=2,allow_nan=False)+"\n",encoding="utf-8")


if __name__ == "__main__":
    main()
