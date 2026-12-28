"""Actual installed ZIP, retained PNG/GLB oracle, native rig and knit axis in Cycles."""
from __future__ import annotations

import copy
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import struct
import subprocess
import sys
from unittest.mock import patch
import zlib

import bpy

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
_saved_path = list(sys.path)
sys.path.insert(0, str(HERE))
try:
    from test_native_attachment_addon import (
        BRIDGE, OUT, LIB, reference, inventory, source_snapshot, configure_render, render, compare,
    )
finally:
    sys.path[:] = _saved_path

CLI = LIB.parent / "reachin-cli"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def write(path, value):
    path.write_text(json.dumps(value, allow_nan=False), encoding="utf-8")
    return path


def invoke(*args):
    process = subprocess.run([str(CLI), *map(str, args)], capture_output=True,
                             text=True, timeout=120)
    assert process.returncode == 0, (process.args, process.stdout, process.stderr)
    return process.stdout


def fixture(body, semantic, rig):
    root = OUT / "source"
    root.mkdir()
    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee", s_end=0.62, open_toe=True, thigh_squish=0.0)
    recipe["export"].update(macro_resolution=256, micro_resolution=64, fit_basis="target_neutral",
                            optics_v1=True, export_lods=True, export_body_squish_morph=False)
    recipe["textile"].update(anisotropy_override=0.8, axis_rotation_override=0.15)
    product = json.loads(invoke("migrate-product", "--recipe", write(root / "recipe.json", recipe),
                                "--namespace", "fixtures/dyed-native"))
    key = product["product"]["key"]
    piece = "fixtures/dyed-native/piece"
    wardrobe = {"wardrobe_version": 1, "context_product": key, "products": [product],
                "pieces": [{"id": piece, "product": key, "scope": "both", "visible": True}],
                "inner_to_outer": [piece]}
    overrides = {"version": 1, "piece_id": piece, "product": key, "scope": "both", "sides": [
        dict(side=side, state="enabled" if side == "left" else "disabled",
             **{name: {"mode": "inherit"} for name in ("length", "material", "knit", "toe", "pattern")})
        for side in ("left", "right")
    ]}
    wp, ep = write(root / "wardrobe.json", wardrobe), write(root / "overrides.json", overrides)
    # Four coarse bands, each containing phase-sensitive 1px stripes at 2x
    # the macro grid. Area mode must combine the two source columns.
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data)))
    rows = [bytes((255 if (x + (y // 32)) % 2 == 0 else 0)
                  if x < 256 else (48 if y < 128 else 200) for x in range(512))
            for y in range(256)]
    mask = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 512, 256, 8, 0, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(b"\0" + row for row in rows))) + chunk(b"IEND", b""))
    digest = sha(mask)
    png = root / ("png-mask-v1-" + digest + ".png")
    png.write_bytes(mask)
    asset = {"id": "fixtures/dyed-native/mask", "revision": 1}
    layers = {"version": 1, "piece_id": piece, "piece_scope": "both",
              "assets": [{"key": asset, "kind": "png_mask", "encoding": "linear_gray",
                          "content_sha256": digest}],
              "layers": [{"id": "bands", "scope": "left", "enabled": True,
                          "source": {"kind": "asset", "key": asset}, "region": {"kind": "full"},
                          "transform": {"offset": [0, 0], "scale": [1, 1], "rotation_deg": 0,
                                        "mirror_u": False, "mirror_v": False,
                                        "address": ["outside_zero", "outside_zero"]},
                          "mask_gain": 1.0, "dye": {"color_linear_rgb": [0.58, 0.07, 0.30], "weight": 0.9},
                          "craft": "print", "craft_intensity": 0.0, "overlap": "over"}]}
    original = write(root / "authored.json", layers)
    retained = OUT / "retained"
    invoke("pattern-layers", "--input", original, "--out", retained)
    original.unlink()
    png.unlink()
    source = retained / "layers.json"
    zero = copy.deepcopy(layers)
    zero["layers"][0]["dye"]["weight"] = 0.0
    zero_file = write(retained / "zero.json", zero)
    common = {"schema": "reachin-blender-dyed-bind.v1", "semantic": semantic, "rig": rig,
              "wardrobe": wardrobe, "leg_overrides": overrides}
    def declaration(doc):
        return dict(common, dye={"document": doc.name, "document_sha256": sha(doc.read_bytes()), "filter": "area"})
    declared = declaration(source)
    empty = declaration(zero_file)
    manifest = write(retained / "binding.json", declared)
    empty_manifest = write(retained / "empty.json", empty)

    # The published sparse chart does not steer dye. Produce the joint package
    # on the real CLI, verifying its LOD0 image digest independently below.
    def chart_corner(needle, fraction, winding, course):
        return {"needle": {"index": needle, "fraction": fraction},
                "course": {"index": course, "fraction": 0.25}, "u_winding": winding}
    # Chart and HostRigV1 topology SHA contracts intentionally have
    # different domain/count prefixes. Bind the chart to the actual source.
    indices = [i for face in body.data.polygons for i in face.vertices]
    topology = sha(b"reachin-body-topology-v1\0" + struct.pack("<QQ",len(body.data.vertices),len(indices)//3)
                   + struct.pack(f"<{len(indices)}I", *indices))
    chart = {"version": 1, "piece_id": piece, "product": key,
             "body_asset": product["body"]["key"], "rest_pattern": product["rest_pattern"]["key"],
             "side": "left", "body_topology_sha256": topology,
             "chart": {"chart_id": "authored-ankle-seam", "mapping_version": 1, "region": "ankle",
                       "course_end": "half_open", "start_mm": 100.0, "length_mm": 200.0,
                       "circumference_mm": 220.0, "needle_count": 100, "course_count": 100},
             "faces": []}
    for i, (tri, vertices) in enumerate(((5124, [2687, 2690, 2691]), (5943, [2687, 3351, 2690]))):
        corners = [chart_corner(99, .5, 0, 10) if v == 2687 else chart_corner(0, .5, 1, 12)
                   if v == 2690 else chart_corner(99, .75, 0, 12)
                   if i == 0 else chart_corner(0, .75, 1, 10) for v in vertices]
        chart["faces"].append({"source_triangle": tri, "source_vertices": vertices, "corners": corners})
    chart_path = write(root / "chart.json", chart)
    cli_base, cli_dye = OUT / "cli-plain", OUT / "cli-dye"
    command = ("single-leg", "--wardrobe", wp, "--overrides", ep, "--chart-map", chart_path)
    invoke(*command, "--out", cli_base)
    invoke(*command, "--dye-layers", source, "--dye-filter", "area", "--out", cli_dye)
    return manifest, empty_manifest, declared, source, cli_base, cli_dye


def glb(path):
    raw = (path / "stocking_lod0.glb").read_bytes()
    size = struct.unpack_from("<I", raw, 12)[0]
    doc = json.loads(raw[20:20+size])
    binary = raw[28+size:]
    def view(i):
        v = doc["bufferViews"][i]
        return binary[v.get("byteOffset", 0):v.get("byteOffset", 0)+v["byteLength"]]
    def attr(index, fmt):
        a = doc["accessors"][index]
        assert not a.get("byteOffset", 0)
        return tuple(struct.iter_unpack(fmt, view(a["bufferView"])))
    primitive = doc["meshes"][0]["primitives"][0]
    a = primitive["attributes"]
    mat = doc["materials"][0]["pbrMetallicRoughness"]
    image = doc["textures"][mat["baseColorTexture"]["index"]]["source"]
    return (view(doc["images"][image]["bufferView"]), attr(a["POSITION"], "<3f"),
            attr(a["TEXCOORD_0"], "<2f"), attr(a["TANGENT"], "<4f"),
            tuple(i[0] for i in attr(primitive["indices"], "<I")))


def rgba_png(data):
    """Independent exact PNG RGBA8 code readback (including all PNG filters)."""
    assert data.startswith(b"\x89PNG\r\n\x1a\n")
    at, streams = 8, []
    while at < len(data):
        size, tag = struct.unpack_from(">I4s", data, at)
        payload = data[at+8:at+8+size]
        assert struct.unpack_from(">I", data, at+8+size)[0] == zlib.crc32(tag + payload)
        if tag == b"IHDR":
            w, h, depth, color, comp, filt, interlace = struct.unpack(">IIBBBBB", payload)
            assert (depth, color, comp, filt, interlace) == (8, 6, 0, 0, 0)
        if tag == b"IDAT":
            streams.append(payload)
        at += 12 + size
    scan = zlib.decompress(b"".join(streams))
    stride = 4*w
    assert len(scan) == h*(stride+1)
    previous, result = bytearray(stride), bytearray()
    def paeth(a, b, c):
        p = a + b - c
        pa, pb, pc = abs(p-a), abs(p-b), abs(p-c)
        return a if pa <= pb and pa <= pc else b if pb <= pc else c
    for line in range(h):
        start = line*(stride+1)
        tag, row = scan[start], bytearray(scan[start+1:start+1+stride])
        assert 0 <= tag <= 4
        for i in range(stride):
            a = row[i-4] if i >= 4 else 0
            b = previous[i]
            c = previous[i-4] if i >= 4 else 0
            pred = (0, a, b, (a+b)//2, paeth(a,b,c))[tag]
            row[i] = (row[i] + pred) & 255
        result += row
        previous = row
    return bytes(result)


def bind(path, *, side="LEFT", axis=False):
    bpy.context.scene.reachin_stockings.micro_knit_axis = axis
    return bpy.ops.reachin.attach_native_stocking(filepath=str(path), side=side, dyed=True)


def reject(path, side, axis, reason, pair, lib):
    before = inventory(), source_snapshot(*pair[:2]), lib.reachin_live_handle_count()
    try:
        result = bind(path, side=side, axis=axis)
    except RuntimeError as exc:
        assert reason in str(exc), (reason, str(exc))
    else:
        assert result == {"CANCELLED"}, result
    assert before == (inventory(), source_snapshot(*pair[:2]), lib.reachin_live_handle_count())
    print("DYED_NATIVE_REJECT", reason, flush=True)


def data_signature(obj):
    mesh = obj.data
    return (tuple(tuple(v.co) for v in mesh.vertices), tuple(l.vertex_index for l in mesh.loops),
            tuple(tuple(uv.vector) for uv in mesh.uv_layers["UVMap"].uv),
            tuple(tuple(v.vector) for v in mesh.attributes["reachin_tangent"].data),
            tuple(v.value for v in mesh.attributes["reachin_tangent_sign"].data),
            tuple(tuple((g.group, g.weight) for g in v.groups) for v in mesh.vertices),
            tuple(tuple(tuple(v.co) for v in key.data) for key in mesh.shape_keys.key_blocks))


def verify_render_uv(obj, mesh):
    loops = obj.data.loops
    uv = obj.data.uv_layers["UVMap"].uv
    assert tuple(loop.vertex_index for loop in loops) == tuple(mesh["indices"])
    assert all(tuple(value.vector) == tuple(mesh["uvs"][loop.vertex_index])
               for loop, value in zip(loops, uv, strict=True))


def world(obj):
    bpy.context.view_layer.update()
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    return tuple(tuple(evaluated.matrix_world @ v.co) for v in evaluated.data.vertices)


def tidy(obj, materials):
    mesh = obj.data
    mats = list(mesh.materials)
    bpy.data.objects.remove(obj, do_unlink=True)
    bpy.data.meshes.remove(mesh)
    for mat in mats:
        materials.discard_unused_material(mat)


def image_data(obj, label):
    material, = obj.data.materials
    node, = [n for n in material.node_tree.nodes if n.label == label]
    assert node.image.packed_file is not None
    return rgba_png(node.image.packed_file.data)


def maxdelta(a, b):
    return max(abs(x-y) for x,y in zip(a,b,strict=True))


def difference(a, b):
    values = [max(abs(a[i+j]-b[i+j]) for j in range(3)) for i in range(0,len(a),4)]
    # Fixed camera background corner strips; no scene or pose changed.
    for y in range(5):
        assert max(values[y*120:y*120+5]) == 0
    assert all(math.isfinite(v) for v in values)
    return {"changed_pixels": sum(v>0.001 for v in values), "max_linear_rgb": max(values)}


def run():
    OUT.mkdir(parents=True, exist_ok=False)
    pair, names = reference()
    body, arm, semantic, manifest = pair
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, native_attachment as native, materials
    addon = Path(native.__file__).resolve().parent
    assert addon.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    lib, loaded, _ = abi.load_library()
    assert loaded.is_relative_to(addon) and sha(loaded.read_bytes()) == sha(LIB.read_bytes())
    good, zero, doc, source, cli_plain, cli_dye = fixture(body, semantic, manifest)
    baseline, dyed = glb(cli_plain), glb(cli_dye)
    assert baseline[1:] == dyed[1:]
    uncolored, colored = rgba_png(baseline[0]), rgba_png(dyed[0])
    assert uncolored[3::4] == colored[3::4] and uncolored != colored
    cli_receipt = json.loads((cli_dye / "single_leg_manifest.json").read_bytes())
    assert cli_receipt["chart_reference"]["lod0_only"] is True
    assert cli_receipt["dye_layers"]["base_color_png_sha256"] == sha(dyed[0])
    assert cli_receipt["dye_layers"]["document"] == "dye_layers.json"
    assert "source_document_embedded" not in cli_receipt["dye_layers"]
    assert "source_resources_embedded" not in cli_receipt["dye_layers"]
    body.select_set(True)
    arm.select_set(True)
    bpy.context.view_layer.objects.active = body
    configure_render(body)
    probe, _ = native.sample(bpy.context, *pair)
    probe["version"] = 1
    before = lib.reachin_live_handle_count()
    handles = {}
    for label, path in (("plain", zero), ("dyed", good)):
        for axis in (False, True):
            _, _, request = native.load_dyed_manifest(str(path), axis)
            with abi.generate_dyed_native_attachment(lib, request, probe, "left") as handle:
                receipt = handle.native_attachment_receipt()
                lod0 = handle.lod0_mesh()
                tex = native._material_inputs(handle, True)
                handles[label, axis] = (receipt, lod0, tex, handle.material())
    assert lib.reachin_live_handle_count() == before
    plain_receipt, mesh, tex, surface = handles["plain", False]
    dye_receipt = handles["dyed", True][0]
    effective = dye_receipt["dyed"]["recipe"]
    assert tuple(map(tuple,mesh["positions"])) == baseline[1]
    assert tuple(mesh["indices"]) == baseline[4]
    assert tuple(map(tuple,mesh["tangents"])) == baseline[3]
    # glTF flips V relative to native UVMap; use f32 rounding at that boundary.
    f32 = lambda x: struct.unpack("<f",struct.pack("<f",x))[0]
    assert tuple((u,f32(1-v)) for u,v in mesh["uvs"]) == baseline[2]
    with abi.generate_native_attachment(lib, json.dumps(effective), probe, "left") as legacy:
        assert legacy.lod0_mesh() == mesh and legacy.material() == surface
        assert legacy.native_attachment_receipt()["binding"] == plain_receipt["binding"]
        assert native._material_inputs(legacy, True) == tex
    for (label, axis), (receipt, current, images, values) in handles.items():
        assert current == mesh and receipt["binding"] == plain_receipt["binding"]
        assert values == surface
        assert images["base_color"]["bytes"] == (colored if label == "dyed" else uncolored)
        assert all(images[k] == v for k,v in tex.items() if k != "base_color")
        provenance = receipt["dyed"]["dye_layers"]
        expected_name = source.name if label == "dyed" else "zero.json"
        assert provenance["document"] == expected_name
        assert provenance["source_document_embedded"] is False
        assert provenance["source_resources_embedded"] is False
        assert provenance["base_color_rgba8_sha256"] == sha(images["base_color"]["bytes"])
        assert receipt["dyed"]["micro_knit_axis_rgba8_sha256"] == (
            sha(images["micro_knit_axis"]["bytes"]) if axis else None)

    bad = good.with_name("bad.json")
    bpy.context.scene.render.engine = "BLENDER_EEVEE"
    reject(good, "LEFT", True, "dyed native knit axis requires Cycles", pair, lib)
    assert bpy.context.scene.render.engine == "BLENDER_EEVEE"
    bpy.context.scene.render.engine = "CYCLES"
    for change, reason in (
        (lambda d:d["dye"].update(document_sha256="0"*64), "document SHA-256 mismatch"),
        (lambda d:d["dye"].update(document="../layers.json"), "sibling retained layer"),
        (lambda d:d["rig"].update(rig_revision=999), "revision mismatch"),
        (lambda d:d["rig"].update(topology_sha256="0"*64), "topology mismatch"),
    ):
        broken = copy.deepcopy(doc)
        change(broken)
        reject(write(bad, broken), "LEFT", True, reason, pair, lib)
    wrong = copy.deepcopy(json.loads(source.read_bytes()))
    wrong["piece_id"] = "wrong"
    wrong_file = write(source.with_name("wrong.json"), wrong)
    broken = copy.deepcopy(doc)
    broken["dye"].update(document=wrong_file.name, document_sha256=sha(wrong_file.read_bytes()))
    reject(write(bad, broken), "LEFT", True, "dye_layers_binding", pair, lib)
    unsuitable = copy.deepcopy(doc)
    unsuitable["wardrobe"]["products"][0]["knit"]["data"]["legacy"]["weave_type"] = "fishnet"
    reject(write(bad, unsuitable), "LEFT", True, "knit axis requires PlainSheerNylon or MicroRib", pair, lib)
    reject(good, "RIGHT", True, "selected side mismatch", pair, lib)
    mask = source.with_name(dye_receipt["dyed"]["dye_layers"]["resources"][0]["file"])
    bytes_before = mask.read_bytes()
    mask.write_bytes(bytes_before + b"changed")
    reject(good, "LEFT", True, "PNG SHA-256 mismatch", pair, lib)
    mask.write_bytes(bytes_before)
    from types import SimpleNamespace
    def missing(*args, **kwargs):
        # Exercise actual optional-symbol preflight, but not a different library.
        return original_generator(SimpleNamespace(
            reachin_generate_native_attachment_v1=lib.reachin_generate_native_attachment_v1,
            reachin_assets_get_native_attachment_json_v1=lib.reachin_assets_get_native_attachment_json_v1),
            *args[1:], **kwargs)
    original_generator = abi.generate_dyed_native_attachment
    with patch.object(abi, "generate_dyed_native_attachment", side_effect=missing):
        reject(good, "LEFT", True, "Core lacks dyed native attachment", pair, lib)
    original_receipt = abi.StaticAssetsView.native_attachment_receipt
    for field, value in (("document", "wrong.json"),
                         ("source_document_embedded", True),
                         ("source_resources_embedded", True)):
        def false_provenance(self):
            receipt = original_receipt(self)
            receipt["dyed"]["dye_layers"][field] = value
            return receipt
        with patch.object(abi.StaticAssetsView, "native_attachment_receipt", false_provenance):
            reject(good, "LEFT", True, "invalid retained dye source provenance receipt", pair, lib)
    original_inputs = native._material_inputs
    def malformed_axis(*args, **kwargs):
        images = original_inputs(*args, **kwargs)
        images["micro_knit_axis"]["color_space"] = 1
        return images
    with patch.object(native, "_material_inputs", side_effect=malformed_axis):
        reject(good, "LEFT", True, "invalid dyed native knit-axis data", pair, lib)
    original_builder = materials.on_stocking_generated
    with patch.object(materials, "on_stocking_generated", side_effect=lambda *a, **k:
                      (original_builder(*a, **k), (_ for _ in ()).throw(ValueError("late joint graph fault")))):
        reject(good, "LEFT", True, "late joint graph fault", pair, lib)

    # The other supported selected side uses a separate declared override,
    # not a mirrored copy of the left attachment or a second active leg.
    right_doc = copy.deepcopy(doc)
    for s in right_doc["leg_overrides"]["sides"]:
        s["state"] = "enabled" if s["side"] == "right" else "disabled"
    right_layers = json.loads(source.read_bytes())
    for layer in right_layers["layers"]:
        layer["scope"] = "right"
    right_source = write(source.with_name("right.json"), right_layers)
    right_doc["dye"].update(document=right_source.name, document_sha256=sha(right_source.read_bytes()))
    right_manifest = write(good.with_name("right-binding.json"), right_doc)
    _, _, request = native.load_dyed_manifest(str(right_manifest), True)
    with abi.generate_dyed_native_attachment(lib, request, probe, "right") as handle:
        right = handle.native_attachment_receipt()
        right_tex = handle.texture_u8(abi.REACHIN_TEXTURE_BASE_COLOR)
        right_mesh = handle.lod0_mesh()
        right_split = {"right": [r["provenance"]["raw_vertex"] for r in right["binding"]["vertices"]]}
    snapshot = source_snapshot(body, arm)
    assert bind(right_manifest, side="RIGHT", axis=True) == {"FINISHED"}
    assert source_snapshot(body, arm) == snapshot
    right_obj, = [o for o in bpy.context.scene.objects if native.ATTACHMENT_PROP in o]
    assert right["dyed"]["dye_layers"]["nonzero_dye_texels_in_cut_rows"] > 5000
    assert right["dyed"]["dye_layers"]["document"] == right_source.name
    assert right["dyed"]["dye_layers"]["source_document_embedded"] is False
    assert right["dyed"]["dye_layers"]["source_resources_embedded"] is False
    assert json.loads(right_obj["reachin_native_dyed_attachment"]) == right["dyed"]
    assert image_data(right_obj,"BaseColor (sRGB, linear A)") == right_tex["bytes"]
    verify_render_uv(right_obj, right_mesh)
    compare(pair, native, probe["rig"], right_split, {"right": right_obj}, "joint_right_neutral")
    tidy(right_obj, materials)
    frames = {}
    signature = posed = None
    split = {"left": [r["provenance"]["raw_vertex"] for r in dye_receipt["binding"]["vertices"]]}
    for label, axis, path in (("plain",False,zero), ("plain",True,zero),
                              ("dyed",False,good), ("dyed",True,good)):
        tag = f"{label}-axis-{int(axis)}"
        arm.pose.bones[names[4]].rotation_mode = "XYZ"
        arm.pose.bones[names[4]].rotation_euler.x = 0
        body.data.shape_keys.key_blocks["pulse"].value = 0
        bpy.context.view_layer.update()
        snapshot = source_snapshot(body, arm)
        assert bind(path, axis=axis) == {"FINISHED"}
        assert source_snapshot(body, arm) == snapshot
        obj, = [o for o in bpy.context.scene.objects if native.ATTACHMENT_PROP in o]
        meta = json.loads(obj["reachin_native_dyed_attachment"])
        assert meta == handles[label,axis][0]["dyed"]
        verify_render_uv(obj, mesh)
        assert image_data(obj,"BaseColor (sRGB, linear A)") == (colored if label == "dyed" else uncolored)
        if axis:
            assert image_data(obj,"Knit axis (Non-Color)") == tex["micro_knit_axis"]["bytes"]
        if signature is None:
            signature = data_signature(obj)
        else:
            assert signature == data_signature(obj)
        neutral = world(obj)
        arm.pose.bones[names[4]].rotation_euler.x = 0.38
        body.data.shape_keys.key_blocks["pulse"].value = 0.65
        observed = world(obj)
        assert max(math.dist(a,b) for a,b in zip(neutral,observed,strict=True)) > .02
        if posed is None:
            posed = observed
        else:
            assert posed == observed
        frames[label,axis] = render(tag)
        if (label,axis) != ("dyed",True):
            tidy(obj, materials)

    compare(pair, native, probe["rig"], split, {"left": obj}, "joint")
    path = OUT / "installed_joint.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(path))
    # Keep an independent evidence copy of the GLBs and export receipts, but
    # remove all referenced source paths and the actual input packages.
    for label, folder in (("plain", cli_plain), ("dyed", cli_dye)):
        for name in ("stocking_lod0.glb", "single_leg_manifest.json", "chart_samples.json"):
            (OUT / f"{label}-{name}").write_bytes((folder / name).read_bytes())
    # Delete all authored/retained input files and exported GLBs: the installed
    # material must use packed images and the native body rig, not source files.
    for folder in (OUT / "source", OUT / "retained", cli_plain, cli_dye):
        for item in folder.iterdir():
            assert item.is_file()
            item.unlink()
        folder.rmdir()
    bpy.ops.wm.open_mainfile(filepath=str(path))
    obj, = [o for o in bpy.context.scene.objects if native.ATTACHMENT_PROP in o]
    assert data_signature(obj) == signature and world(obj) == posed
    verify_render_uv(obj, mesh)
    assert image_data(obj,"BaseColor (sRGB, linear A)") == colored
    assert image_data(obj,"Knit axis (Non-Color)") == tex["micro_knit_axis"]["bytes"]
    reopened = render("reopened")
    assert maxdelta(reopened,frames["dyed",True]) <= 1e-6
    diffs = {f"dye_axis_{int(axis)}": difference(frames["plain",axis],frames["dyed",axis])
             for axis in (False,True)}
    diffs.update({f"axis_{label}":difference(frames[label,False],frames[label,True])
                  for label in ("plain","dyed")})
    assert all(d["changed_pixels"] >= 20 and d["max_linear_rgb"] > .003 for d in diffs.values()), diffs
    assert lib.reachin_live_handle_count() == before
    report = {"vertices": len(mesh["positions"]), "triangles": len(mesh["indices"])//3,
              "dye_rgba8_sha": sha(colored), "axis_rgba8_sha": sha(tex["micro_knit_axis"]["bytes"]),
              "source_rig_sha": dye_receipt["binding"]["source_rig_sha256"], "comparisons": diffs,
              "reopened_max_delta": maxdelta(reopened,frames["dyed",True]), "negative_cases": 15}
    write(OUT / "report.json", report)
    print("BLENDER53_DYED_NATIVE_ATTACHMENT_PASS", json.dumps(report,allow_nan=False), flush=True)


if __name__ == "__main__":
    assert bpy.app.background and bpy.app.version == (5,3,0) and bpy.app.build_hash == b"02f0899d78e3"
    run()
