"""Installed production single-side pose-optics snapshot regression (Blender 5.3)."""
from __future__ import annotations
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import sys
import struct
import zlib
from unittest.mock import patch

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
_path = list(sys.path)
sys.path.insert(0, str(HERE))
try:
    from test_native_attachment_addon import BRIDGE, OUT, LIB, reference, inventory, configure_render, render
finally:
    sys.path[:] = _path


def sha(data):
    return hashlib.sha256(data).hexdigest()


def capture_pose(obj):
    bpy.context.view_layer.update()
    ev = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    return tuple(tuple(v.co) for v in ev.data.vertices)


def fit_proxy(body, obj):
    bpy.context.view_layer.update()
    deps = bpy.context.evaluated_depsgraph_get()
    def tree(o):
        ev = o.evaluated_get(deps)
        m = ev.data
        m.calc_loop_triangles()
        vs = [ev.matrix_world @ v.co for v in m.vertices]
        return BVHTree.FromPolygons(vs, [tuple(t.vertices) for t in m.loop_triangles], all_triangles=True), vs
    bt, _ = tree(body)
    gt, points = tree(obj)
    inside = 0
    for v in points:
        p, n, _, d = bt.find_nearest(v)
        if p is not None and (v-p).dot(n) < 0 and d > 0.00015:
            inside += 1
    return {"triangle_pairs": len(bt.overlap(gt)), "vertices_inside_gt_0.15mm": inside}


def independent_ratios(snapshot):
    # Explicit two-edge Jacobian in chart space, calculated independently in Python doubles.
    def metric(p, t):
        a = Vector((t[1][0]-t[0][0], t[1][1]-t[0][1]))
        b = Vector((t[2][0]-t[0][0], t[2][1]-t[0][1]))
        det = a.x*b.y-a.y*b.x
        x, y = Vector(p[1])-Vector(p[0]), Vector(p[2])-Vector(p[0])
        u, v = (x*b.y-y*a.y)/det, (y*a.x-x*b.x)/det
        return [u.length, v.length, u.cross(v).length, u.dot(v)/(u.length*v.length)]
    vals = []
    grouped = {}
    for tri in zip(*[iter(snapshot["indices"])]*3, strict=True):
        uv = [snapshot["uvs"][i] for i in tri]
        n = metric([snapshot["neutral_positions"][i] for i in tri], uv)
        p = metric([snapshot["posed_positions"][i] for i in tri], uv)
        rel = [p[i]/n[i] for i in range(3)] + [p[3]-n[3]]
        # V bands, not claimed anatomical/measured textile regions.
        band = min(9, int(sum(t[1] for t in uv)/3*10))
        grouped.setdefault(band, []).append(rel)
        vals.append(rel)
    extrema = [[min(v[i] for v in vals), max(v[i] for v in vals)] for i in range(4)]
    return extrema, {str(k): [sum(v[i] for v in rows)/len(rows) for i in range(4)]
                     for k, rows in sorted(grouped.items())}


def png_raw(path, texture):
    w, h, channels = (texture[k] for k in ("width", "height", "channels"))
    assert channels in (3, 4) and len(texture["bytes"]) == w*h*channels
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag+data))
    rows = b"".join(b"\0" + texture["bytes"][y*w*channels:(y+1)*w*channels] for y in range(h))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w,h,8,2 if channels==3 else 6,0,0,0))
                     + chunk(b"IDAT",zlib.compress(rows)) + chunk(b"IEND",b""))


def display_png(label):
    scene = bpy.context.scene
    settings = scene.render.image_settings
    old_format, old_depth = settings.file_format, settings.color_depth
    try:
        settings.file_format, settings.color_depth = "PNG", "8"
        bpy.data.images["Render Result"].save_render(str(OUT/f"{label}.png"), scene=scene)
    finally:
        settings.file_format, settings.color_depth = old_format, old_depth


def texture_proof(lib, recipe, snapshot, side, label, abi):
    maps = {}
    with abi.generate_native_pose_optics(lib, recipe, snapshot, side) as handle:
        for name, kind in (("base",abi.REACHIN_TEXTURE_BASE_COLOR), ("optics",abi.REACHIN_TEXTURE_OPTICS_V1),
                           ("orm",abi.REACHIN_TEXTURE_ORM), ("normal",abi.REACHIN_TEXTURE_NORMAL)):
            data = handle.texture_u8(kind)
            png_raw(OUT/f"{label}_{name}.png", data)
            maps[name] = data
        receipt = handle.native_attachment_receipt()
    return maps, receipt


def main():
    pair, names = reference()
    body, arm, semantic, manifest = pair
    # Smooth local axial deformation of the actual Standard source, authored
    # before attachment so all shape mapping is the production transfer.
    pulse = body.data.shape_keys.key_blocks["pulse"]
    basis = body.data.shape_keys.reference_key
    for v, original in zip(pulse.data, basis.data, strict=True):
        v.co = original.co
        x, _, z = v.co
        if x > 0:
            v.co.z += 0.010 * math.exp(-((z-0.34)/0.13)**2)
    pulse.value = 0
    bpy.context.view_layer.update()
    OUT.mkdir(parents=True, exist_ok=False)
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, pose_optics as pose, native_attachment as native
    lib, loaded, _ = abi.load_library()
    assert sha(loaded.read_bytes()) == sha(LIB.read_bytes())
    configure_render(body)
    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee", s_end=0.62, open_toe=True, thigh_squish=0.)
    recipe["export"].update(macro_resolution=256, micro_resolution=64, fit_basis="target_neutral",
                            optics_v1=True, export_lods=False, export_body_squish_morph=False)
    recipe_path = OUT/"neutral.rsk.json"
    recipe_path.write_text(json.dumps(recipe))
    bind = OUT/"binding.json"
    bind.write_text(json.dumps(dict(schema=native.MANIFEST_SCHEMA, semantic=semantic, rig=manifest)))
    assert bpy.ops.reachin.load_recipe_json(filepath=str(recipe_path)) == {"FINISHED"}
    body.select_set(True)
    arm.select_set(True)
    assert bpy.ops.reachin.attach_native_stocking(filepath=str(bind), side="LEFT") == {"FINISHED"}
    obj, = [o for o in bpy.context.scene.objects if o.get(native.ATTACHMENT_PROP)]
    print("POSE_CAPTURE", obj.get(pose.PROVENANCE) is not None, obj.get(pose.PROVENANCE+"_error"), flush=True)
    assert pose.PROVENANCE in obj, obj.get(pose.PROVENANCE+"_error")
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    meta, provenance, old, axis, snapshot = pose._validated(bpy.context, obj)
    # Exact identity in ABI order independently of numerical LBS readback.
    identity = copy.deepcopy(snapshot)
    identity["posed_positions"] = identity["neutral_positions"]
    maps_neutral, exact = texture_proof(lib, provenance["recipe"], identity, "left", "neutral", abi)
    assert exact["identity_pose"] and all(v == 0 for v in exact["changed_texels"].values())
    print("POSE_IDENTITY", exact["metrics"], flush=True)
    before_pose, before_mesh = capture_pose(obj), obj.data
    neutral_image = render("neutral")
    neutral_fit = fit_proxy(body, obj)
    pulse.value = 0.85
    bpy.context.view_layer.update()
    posed = capture_pose(obj)
    assert posed != before_pose
    posed_fit = fit_proxy(body, obj)
    assert neutral_fit == posed_fit == {"triangle_pairs":0,"vertices_inside_gt_0.15mm":0}
    print("POSE_FIT", neutral_fit, posed_fit, flush=True)
    # Same actual posed geometry, legacy material vs refreshed material.
    legacy = render("posed_legacy_material")
    display_png("posed_legacy_display")
    meta, p, mat, axis, snapshot = pose._validated(bpy.context, obj)
    extrema, groups = independent_ratios(snapshot)
    print("POSE_INDEPENDENT_METRICS", json.dumps({"extrema":extrema,"v_bands":groups}), flush=True)
    assert bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}
    receipt = json.loads(obj[pose.RECEIPT])
    maps_pose, independent_receipt = texture_proof(lib, provenance["recipe"], snapshot, "left", "posed", abi)
    assert independent_receipt == receipt
    previous_digest = p["material_sha256"]
    assert obj.data == before_mesh and capture_pose(obj) == posed
    assert mat.use_fake_user and mat in bpy.data.materials.values()
    assert pose._material_digest(mat) == previous_digest
    assert json.loads(obj[pose.PROVENANCE])["previous_material"] == mat.name
    assert obj.data.materials[0] != mat and all(receipt["changed_texels"][k] > 0 for k in ("base_alpha","optics_v1"))
    for key, want in zip(("hoop_ratio","axial_ratio","area_ratio","shear_delta"), extrema):
        assert max(abs(x-y) for x,y in zip(receipt["metrics"][key],want)) < 2e-4, (key,receipt["metrics"][key],want)
    changed = render("posed_refreshed_material")
    display_png("posed_refreshed_display")
    delta = [max(abs(changed[i+j]-legacy[i+j]) for j in range(3)) for i in range(0,len(legacy),4)]
    assert max(delta) > 0.002 and sum(d > 0.0005 for d in delta) > 20, (max(delta),sum(d > 0.0005 for d in delta))
    print("POSE_RENDER_CHANGE", json.dumps({"pixels":sum(d>0.0005 for d in delta),"max_rgb":max(delta),
                                            "metrics":receipt["metrics"],"changed_texels":receipt["changed_texels"]}), flush=True)
    # Independently report raw alpha and normal-incidence Optics V1 channel
    # response by the same fixed V bands, not a calibrated attenuation model.
    w = maps_pose["base"]["width"]
    regional = {}
    for band in range(10):
        pixels = [y*w+x for y in range(w) for x in range(w)
                  if min(9,int((1-(y+0.5)/w)*10)) == band]
        def mean(data):
            ba = data["base"]["bytes"]; op = data["optics"]["bytes"]
            return [sum(ba[4*i+3] for i in pixels)/len(pixels)/255,
                    sum(op[3*i]-op[3*i+1]+op[3*i+2] for i in pixels)/len(pixels)/255]
        regional[str(band)] = {"neutral":mean(maps_neutral),"posed":mean(maps_pose)}
    print("POSE_REGIONAL_OPTICS",json.dumps(regional),flush=True)
    (OUT/"receipt.json").write_text(json.dumps({"receipt":receipt,"independent_v_bands":groups,
                                               "raw_optical_v_bands":regional,
                                               "neutral_fit_proxy":neutral_fit,"posed_fit_proxy":posed_fit},indent=2))

    def reject_op(contains, *, roughness=False):
        start = inventory(); m = obj.data.materials[0]; source = obj[pose.PROVENANCE]; rec = obj[pose.RECEIPT]
        slot = (obj.material_slots[0].link,obj.material_slots[0].material)
        old_fake_user = m.use_fake_user
        try:
            out = (bpy.ops.reachin.refresh_pose_optics(refresh_roughness=True) if roughness
                   else bpy.ops.reachin.refresh_pose_optics())
        except RuntimeError as e: assert contains in str(e), str(e)
        else: assert out == {"CANCELLED"}
        assert inventory() == start and obj.data.materials[0] == m and obj[pose.PROVENANCE] == source and obj[pose.RECEIPT] == rec
        assert (obj.material_slots[0].link,obj.material_slots[0].material)==slot
        assert m.use_fake_user == old_fake_user
        print("POSE_ROUGHNESS_NON_DYED_REFUSE" if roughness else "POSE_REJECT", contains, flush=True)
    reject_op("pose roughness opt-in requires a certified placed dyed attachment", roughness=True)
    # Modified graph, additional modifier, corrupted provenance/corner order,
    # bad posed metrics, wrong side, and late material staging rejection.
    material = obj.data.materials[0]
    bs = next(n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    prior = bs.inputs["IOR"].default_value
    bs.inputs["IOR"].default_value = 1.7
    reject_op("edited or replaced")
    bs.inputs["IOR"].default_value = prior
    alt = bpy.data.materials.new("Artist object override")
    obj.material_slots[0].link = "OBJECT"
    obj.material_slots[0].material = alt
    reject_op("object-linked or overridden")
    obj.material_slots[0].link = "DATA"
    assert obj.material_slots[0].material == material
    if alt.users == 0: bpy.data.materials.remove(alt)
    bs.inputs["IOR"].keyframe_insert("default_value",frame=1)
    reject_op("animated managed")
    material.node_tree.animation_data_clear()
    original_displacement = material.displacement_method
    material.displacement_method = "BOTH"
    reject_op("edited or replaced")
    material.displacement_method = original_displacement
    base_link = bs.inputs["Base Color"].links[0]
    assert not base_link.is_muted
    base_link.is_muted = True
    reject_op("edited or replaced")
    assert base_link.is_muted
    base_link.is_muted = False
    correction = material.cycles.use_bump_map_correction
    material.cycles.use_bump_map_correction = not correction
    reject_op("edited or replaced")
    material.cycles.use_bump_map_correction = correction
    texnode = next(n for n in material.node_tree.nodes if n.type == "TEX_IMAGE")
    sx = texnode.texture_mapping.scale[0]
    texnode.texture_mapping.scale[0] = .75
    reject_op("edited or replaced")
    texnode.texture_mapping.scale[0] = sx
    brightness = texnode.color_mapping.brightness
    texnode.color_mapping.brightness = .75
    reject_op("edited or replaced")
    texnode.color_mapping.brightness = brightness
    element = texnode.color_mapping.color_ramp.elements[0]
    color = element.color[:]
    element.color[0] = .32
    reject_op("edited or replaced")
    element.color = color
    original_semantic_revision = body.data["rs_semantic_revision"]
    body.data["rs_semantic_revision"] += 1
    reject_op("stale native source")
    body.data["rs_semantic_revision"] = original_semantic_revision
    garment_pulse = obj.data.shape_keys.key_blocks["pulse"]
    garment_pulse.mute = True
    reject_op("binding has changed")
    garment_pulse.mute = False
    driver = obj.data.shape_keys.animation_data.drivers.find(garment_pulse.path_from_id("value"))
    driver.mute = True
    reject_op("shape driver changed")
    driver.mute = False
    target = driver.driver.variables[0].targets[0]
    orig_target = target.data_path
    target.data_path = body.data.shape_keys.reference_key.path_from_id("value")
    reject_op("shape driver target changed")
    target.data_path = orig_target
    pulse.vertex_group = body.vertex_groups[0].name
    reject_op("binding has changed")
    pulse.vertex_group = ""
    obj.show_only_shape_key = True
    reject_op("show-only shape key")
    obj.show_only_shape_key = False
    bpy.context.view_layer.update()
    unwanted = obj.modifiers.new("Disallowed", "SUBSURF")
    reject_op("unsupported modifier stack")
    obj.modifiers.remove(unwanted)
    doc = json.loads(obj[pose.PROVENANCE]); saved = obj[pose.PROVENANCE]
    doc["chart_sha256"] = "0"*64
    obj[pose.PROVENANCE] = json.dumps(doc)
    reject_op("neutral chart differs")
    obj[pose.PROVENANCE] = saved
    for kind in ("wrong_side", "changed_uv", "degenerate_pose"):
        trial = copy.deepcopy(snapshot)
        side = "left"
        if kind == "wrong_side": side = "right"
        elif kind == "changed_uv": trial["uvs"][0][0] += 0.01
        else:
            a,b,_ = trial["indices"][:3]
            trial["posed_positions"][b] = trial["posed_positions"][a]
        try:
            with abi.generate_native_pose_optics(lib, provenance["recipe"], trial, side): pass
        except abi.ReachinAbiError: pass
        else: raise AssertionError(kind)
        print("POSE_REJECT", kind, flush=True)
    # Force a late generated graph failure: old material and scene inventory retained.
    pulse.value = 0.65
    bpy.context.view_layer.update()
    with patch("reachin_stockings.pose_optics._material_digest", side_effect=[
        pose._material_digest(obj.data.materials[0]), ValueError("late material probe")
    ]):
        reject_op("late material probe")
    # Fail after the old material has been retained and the slot swapped;
    # rollback restores both the effective slot and previous fake-user state.
    assigned = obj.active_material
    assert not assigned.use_fake_user
    with patch("reachin_stockings.pose_optics._effective_material", side_effect=[
        assigned, ValueError("late effective assignment")
    ]):
        reject_op("late effective assignment")
    pulse.value = 0.85
    bpy.context.view_layer.update()

    blend = OUT/"pose_snapshot.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    bind.unlink(); recipe_path.unlink()
    bpy.ops.wm.open_mainfile(filepath=str(blend))
    obj = next(o for o in bpy.context.scene.objects if pose.RECEIPT in o)
    assert json.loads(obj[pose.RECEIPT]) == receipt
    reopen = render("reopen")
    assert max(abs(a-b) for a,b in zip(changed,reopen)) <= 1e-6
    # Reopen may refresh from persisted body, recipe and attachment, without
    # any source manifest or recipe file; same pose yields same render.
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    same = obj.data.materials[0]
    before = inventory()
    assert bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}
    assert inventory() == before and obj.data.materials[0] == same
    assert json.loads(obj[pose.RECEIPT]) == receipt
    replay = render("reopen_refresh")
    assert max(abs(a-b) for a,b in zip(changed,replay)) <= 1e-6
    # A changed pose creates one fresh effective material copy, never deletes
    # the previously assigned generated material or the unassigned original.
    old_digest = pose._material_digest(same)
    original_name = json.loads(obj[pose.PROVENANCE])["previous_material"]
    original_mat = bpy.data.materials[original_name]
    original_digest = pose._material_digest(original_mat)
    src = obj[native.SOURCE_PROP]
    src.data.shape_keys.key_blocks["pulse"].value = .65
    bpy.context.view_layer.update()
    assert bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}
    assert obj.active_material != same and same.use_fake_user and original_mat.use_fake_user
    assert pose._material_digest(same) == old_digest and pose._material_digest(original_mat) == original_digest
    # A full/static pair must be explicitly rejected, not routed into a shared atlas.
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.rebuild_material = True
    assert bpy.ops.reachin.generate_stocking() == {"FINISHED"}
    pair_obj = settings.generated_bundled_object
    assert pair_obj and "reachin_stockings_meta" in pair_obj
    bpy.ops.object.select_all(action="DESELECT")
    pair_obj.select_set(True)
    bpy.context.view_layer.objects.active = pair_obj
    before, oldslots = inventory(), list(pair_obj.data.materials)
    try: result = bpy.ops.reachin.refresh_pose_optics()
    except RuntimeError as e: assert "static/full-pair" in str(e), str(e)
    else: assert result == {"CANCELLED"}
    assert inventory() == before and list(pair_obj.data.materials) == oldslots
    print("POSE_REJECT static/full-pair",flush=True)
    print("BLENDER53_POSE_OPTICS_PASS", json.dumps({"changed_pixels":sum(d>0.0005 for d in delta),
          "max_rgb":max(delta),"packed_reopen_rgb_max_delta":max(abs(a-b) for a,b in zip(changed,reopen)),
          "neutral_fit":neutral_fit,"posed_fit":posed_fit}), flush=True)


if __name__ == "__main__":
    assert __debug__ and bpy.app.background and not bpy.data.filepath
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    main()
