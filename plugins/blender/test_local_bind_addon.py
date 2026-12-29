"""Installed ZIP test for explicit rigid placement of the exact local reference."""
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import sys
from unittest.mock import patch

import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
try:
    from test_native_attachment_addon import (
        BRIDGE, HERE, LIB, OUT, ROOT, generated, host, operation, oracle,
        reference, refuse, source_snapshot,
    )
finally:
    sys.path.pop(0)


def pose(body, arm, names, left, right, pulse):
    for i, angle in ((4, left), (12, right)):
        bone = arm.pose.bones[names[i]]
        bone.rotation_mode = "XYZ"
        bone.rotation_euler.x = math.radians(angle)
    body.data.shape_keys.key_blocks["pulse"].value = pulse
    bpy.context.view_layer.update()


def check(objects, body, arm, baseline, predictions, label, *,
          schema="reachin-blender-local-bind.v1"):
    assert set(objects) == {"left", "right"} and len(bpy.data.armatures) == 1
    graph = bpy.context.evaluated_depsgraph_get()
    result = {}
    for side, obj in objects.items():
        mesh, roots = baseline[side]
        prediction = predictions[side]
        assert obj.parent == body and obj.modifiers[0].object == arm and len(obj.modifiers) == 1
        assert obj["reachin_native_attachment_source"] == body
        assert json.loads(obj["reachin_local_bind"])["schema"] == schema
        evaluated = obj.evaluated_get(graph)
        for data in (obj.data, evaluated.data):
            assert [loop.vertex_index for loop in data.loops] == mesh["indices"]
            uv = data.uv_layers["UVMap"].uv
            assert all(tuple(uv[l.index].vector) == tuple(mesh["uvs"][l.vertex_index])
                       for l in data.loops)
        assert [roots[i] for i in mesh["indices"]] == prediction["indices"]
        norm, error = 0, 0
        coords = []
        for v, actual, raw, neutral in zip(obj.data.vertices, evaluated.data.vertices,
                                            roots, mesh["positions"], strict=True):
            assert tuple(v.co) == host(neutral)
            weights = {arm.data.bones[obj.vertex_groups[g.group].name]["rs_id"]: g.weight
                       for g in v.groups}
            expected = {w["joint_id"]: w["weight"] for w in prediction["vertices"][raw]["influences"]}
            assert len(weights) == 8 and weights.keys() == expected.keys()
            assert all(abs(weights[k] - expected[k]) <= 1e-6 for k in weights)
            norm = max(norm, abs(sum(weights.values())-1))
            point = tuple(evaluated.matrix_world @ actual.co)
            want = body.matrix_world @ Vector(host(prediction["posed"][raw]))
            distance = math.dist(point, want)
            assert distance <= 1e-5, (label, side, v.index, distance)
            error = max(error, distance)
            coords.append(point)
        assert norm <= 1e-6
        result[side] = coords
        print("LOCAL_BIND", json.dumps(dict(case=label, side=side, vertices=len(coords),
              corners=len(mesh["indices"]), norm=norm, error_m=error), allow_nan=False), flush=True)
    return result


def run():
    pair, names = reference()
    body, arm, semantic, manifest = pair
    OUT.mkdir(parents=True, exist_ok=False)
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, native_attachment as native
    lib, path, _ = abi.load_library()
    installed = Path(native.__file__).resolve().parent
    assert installed.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    assert path.is_relative_to(installed)
    assert hashlib.sha256(path.read_bytes()).digest() == hashlib.sha256(LIB.read_bytes()).digest()
    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee", s_end=0.62, open_toe=True, thigh_squish=0.0)
    recipe["export"]["fit_basis"] = "target_neutral"
    recipe_path = OUT / "neutral.rsk.json"
    recipe_path.write_text(json.dumps(recipe))
    assert bpy.ops.reachin.load_recipe_json(filepath=str(recipe_path)) == {"FINISHED"}
    body.select_set(True)
    arm.select_set(True)
    assert bpy.ops.reachin.attach_native_stocking.poll()
    before = lib.reachin_live_handle_count()

    # Independent control in the original world frame. No placement path is
    # used to compute expected weights, split corner UVs or posed positions.
    neutral, _ = native.sample(bpy.context, *pair)
    baseline = {}
    for side in ("left", "right"):
        with abi.generate_native_attachment(lib, bpy.context.scene.reachin_stockings.recipe_json,
                                            dict(neutral, version=1), side) as h:
            rows = h.native_attachment_receipt()["binding"]["vertices"]
            baseline[side] = h.lod0_mesh(), [r["provenance"]["raw_vertex"] for r in rows]
    cases = {"neutral": (0, 0, 0), "left": (112, 0, 0), "both": (112, 96, 0.65)}
    predictions = {}
    for label, values in cases.items():
        pose(body, arm, names, *values)
        probe, _ = native.sample(bpy.context, *pair, previous=neutral["rig"])
        predictions[label] = {p["side"]: p for p in oracle(str(BRIDGE), probe) if p["lod"] == 0}
    pose(body, arm, names, *cases["neutral"])
    root = bpy.data.objects.new("Character placement", None)
    bpy.context.collection.objects.link(root)
    arm.parent = body.parent = root
    placement = (Matrix.Translation((1.25, -2.5, 0.375))
                 @ Matrix.Rotation(0.69, 4, "Z") @ Matrix.Rotation(-0.22, 4, "X"))
    arm.matrix_world = placement @ arm.matrix_world
    body.matrix_world = placement
    bpy.context.view_layer.update()
    matrices = {name: [x for row in obj.matrix_world for x in row]
                for name, obj in (("body_world", body), ("arm_world", arm))}
    doc = dict(schema=native.LOCAL_MANIFEST_SCHEMA, semantic=semantic, rig=manifest, placement=matrices)
    declaration = OUT / "placed.json"
    declaration.write_text(json.dumps(doc))
    bad = OUT / "invalid.json"
    bad.write_text(json.dumps(dict(schema=native.MANIFEST_SCHEMA, semantic=semantic, rig=manifest)))
    refuse(bad, "LEFT", "exact neutral Standard reference", pair)
    for name in matrices:
        stale = matrices[name].copy()
        stale[3] += 0.01
        bad.write_text(json.dumps(dict(doc, placement={**matrices, name: stale})))
        refuse(bad, "LEFT", f"stale {name}", pair)
    bad.write_text(json.dumps(dict(doc, placement=dict(matrices, body_world=[True]*16))))
    refuse(bad, "LEFT", "invalid body_world", pair)
    body.scale.x = 1.1
    bpy.context.view_layer.update()
    refuse(declaration, "LEFT", "non-rigid transform", pair)
    body.scale.x = 1
    bpy.context.view_layer.update()
    # Changing the body's local reference geometry must still trip Rust's
    # exact reference guard even if the declared transforms are up to date.
    point = body.data.vertices[0]
    basis = body.data.shape_keys.reference_key.data[0]
    initial = point.co.copy()
    point.co.x = basis.co.x = initial.x + 0.001
    bpy.context.view_layer.update()
    refuse(declaration, "LEFT", "exact neutral Standard reference", pair)
    body.data.vertices[0].co = initial
    body.data.shape_keys.reference_key.data[0].co = initial
    body.data.update()
    bpy.context.view_layer.update()
    original = source_snapshot(body, arm)
    assert operation(declaration, "LEFT") == {"FINISHED"}
    left = generated(native)["left"]
    build = native.materials.on_stocking_generated

    def fault(*args, **kwargs):
        build(*args, **kwargs)
        raise ValueError("placed late material fault")

    with patch.object(native.materials, "on_stocking_generated", side_effect=fault):
        refuse(declaration, "RIGHT", "placed late material fault", pair)
    assert generated(native) == {"left": left}
    assert operation(declaration, "RIGHT") == {"FINISHED"}
    assert source_snapshot(body, arm) == original and lib.reachin_live_handle_count() == before
    objects = generated(native)
    local, _ = native.sample(bpy.context, *pair, placement=matrices)
    # The bind receipt must actually use the declared relative armature
    # frame, even though a common rigid transform cancels in the weights.
    for a, b in zip(local["rig"]["joints"], neutral["rig"]["joints"], strict=True):
        assert a["id"] == b["id"]
        assert max(abs(x-y) for x, y in zip(a["bind_world_matrix"], b["bind_world_matrix"],
                                          strict=True)) <= 1e-6
    digests = {row["side"]: row["source_rig_sha256"] for row in oracle(str(BRIDGE), local)
               if row["lod"] == 0}
    for obj in objects.values():
        meta = json.loads(obj[native.ATTACHMENT_PROP])
        assert meta["source_rig_sha256"] == digests[obj["reachin_attachment_side"]]
    positions = {}
    for label, values in cases.items():
        pose(body, arm, names, *values)
        positions[label] = check(objects, body, arm, baseline, predictions[label], label)
    assert positions["left"]["right"] == positions["neutral"]["right"]
    assert positions["left"]["left"] != positions["neutral"]["left"]
    assert all(positions["both"][s] != positions["left"][s] for s in objects)
    root.location = (-0.25, 0.5, 1.0)
    root.rotation_euler.z = -0.33
    bpy.context.view_layer.update()
    moved = check(objects, body, arm, baseline, predictions["both"], "root_motion")
    assert all(moved[s] != positions["both"][s] for s in objects)
    root.location = root.rotation_euler = (0, 0, 0)
    bpy.context.view_layer.update()
    path = str(OUT / "placed.blend")
    bpy.ops.wm.save_as_mainfile(filepath=path)
    bpy.ops.wm.open_mainfile(filepath=path)
    body, arm = bpy.data.objects["Surface"], bpy.data.objects["Control"]
    objects = generated(native)
    assert check(objects, body, arm, baseline, predictions["both"], "reopen") == positions["both"]
    pose(body, arm, names, *cases["neutral"])
    assert check(objects, body, arm, baseline, predictions["neutral"], "return") == positions["neutral"]
    print("BLENDER53_LOCAL_BIND_PASS", flush=True)


if __name__ == "__main__":
    if not __debug__ or not bpy.app.background or bpy.data.filepath:
        raise RuntimeError("requires fresh background Blender with assertions")
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    run()
