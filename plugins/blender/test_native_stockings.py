"""Run in disposable Blender 5.3 factory startup only."""
from unittest.mock import patch
import json
import math
from pathlib import Path
import subprocess
import sys

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from native_source import sample, topology
from native_stockings import attach, host, oracle, register_reference_operator
from test_native_source import fixture, bridge, context

output = Path(sys.argv[sys.argv.index("--")+2])


def reference():
    body, arm, semantic, manifest, names = fixture(False)
    data = json.loads(subprocess.check_output([bridge, "--body"], timeout=120))
    body.shape_key_clear()
    body.data.clear_geometry()
    body.vertex_groups.clear()
    for name in names:
        body.vertex_groups.new(name=name)
    body.location = body.rotation_euler = (0, 0, 0)
    coords = list(map(host, data["positions"]))
    body.data.from_pydata(coords, [], list(zip(*[iter(data["indices"])] * 3, strict=True)))
    sides = ["left" if x >= 0 else "right" for x, _, _ in coords]
    for side in ("left", "right"):
        for i in data[side]:
            sides[i] = side
    for i, side in enumerate(sides):
        start = 1 if side == "left" else 9
        for j in range(8):
            body.vertex_groups[names[start+j]].add([i], 0.3 if j == i % 8 else 0.1, "REPLACE")
    body.shape_key_add(name="Basis")
    pulse = body.shape_key_add(name="pulse", from_mix=False)
    pulse.value = 0
    for i, v in enumerate(pulse.data):
        if i % 3:
            v.co.y += 0.015 if sides[i] == "left" else -0.009
    manifest.update(vertex_sides=sides, topology_sha256=topology(body.data)[1])
    context.view_layer.update()
    return (body, arm, semantic, manifest), names


def check(pair, objects, rig, label):
    arm = pair[1]
    context.view_layer.update()
    probe, _ = sample(context, *pair, previous=rig)
    graph = context.evaluated_depsgraph_get()
    results = []
    predictions = oracle(bridge, probe)
    for obj, item in zip(objects, predictions, strict=True):
        assert obj["rs_lod"] == item["lod"]
        assert obj["rs_source_rig_sha256"] == item["source_rig_sha256"]
        assert obj["rs_side"] == item["side"]
        assert len(obj.modifiers) == 1 and obj.modifiers[0].object == arm
        assert topology(obj.data)[0] == item["indices"]
        assert len(set(item["roots"])) == len(item["positions"])
        norm = 0
        for v, row in zip(obj.data.vertices, item["vertices"], strict=True):
            actual = {arm.data.bones[obj.vertex_groups[g.group].name]["rs_id"]: g.weight
                      for g in v.groups}
            expected = {w["joint_id"]: w["weight"] for w in row["influences"]}
            assert len(actual) == 8 and actual.keys() == expected.keys()
            assert all(abs(actual[k]-expected[k]) < 1e-6 for k in actual)
            norm = max(norm, abs(sum(actual.values())-1))
        evaluated = obj.evaluated_get(graph)
        coords = [(evaluated.matrix_world @ v.co)[:] for v in evaluated.data.vertices]
        errors = [math.dist(p, host(q)) for p, q in zip(coords, item["posed"], strict=True)]
        assert norm <= 1e-6 and all(e <= 1e-5 for e in errors), (norm, max(errors))
        print("STOCKINGS", json.dumps(dict(case=label, side=item["side"], vertices=len(coords),
              residual_m=max(errors), norm=norm, lod=item["lod"], retained=item["retained_face_vertices"],
              digest=item["source_rig_sha256"])), flush=True)
        results.append(coords)
    if label == "combined":
        # Independent replay can feed probe.json to the Rust example and
        # compare each posed point to Blender's measured world coordinates.
        for name, values in [("probe", probe), ("oracle", predictions), ("world", results)]:
            (output / (name + ".json")).write_text(json.dumps(values, allow_nan=False))
    return results


def reject(operation, reason):
    before = [set(collection.keys()) for collection in
              (bpy.data.objects, bpy.data.meshes, bpy.data.armatures, bpy.data.shape_keys)]
    try:
        operation()
    except ValueError as exc:
        assert reason in str(exc), exc
    else:
        raise AssertionError(f"accepted {reason}")
    assert before == [set(collection.keys()) for collection in
                      (bpy.data.objects, bpy.data.meshes, bpy.data.armatures, bpy.data.shape_keys)]
    print("REJECTED", reason, flush=True)


def negative_controls(pair, rig, items):
    body, arm, semantic, manifest = pair
    reject(lambda: attach(context, body, arm, semantic, dict(manifest, rig_revision=8), bridge),
           "revision mismatch")
    reject(lambda: attach(context, body, arm, semantic, dict(manifest, topology_sha256="0"*64),
                          bridge), "topology mismatch")
    group = body.vertex_groups[body.data.vertices[0].groups[0].group]
    old = group.weight(0)
    group.add([0], 0.99, "REPLACE")
    reject(lambda: attach(context, *pair, bridge), "weight normalization")
    group.add([0], old, "REPLACE")
    probe, _ = sample(context, *pair)
    probe["rig"]["bind_mesh"]["positions"][0][0] += 0.002
    reject(lambda: oracle(bridge, probe), "expected exact neutral reference body")
    key = body.data.shape_keys.key_blocks["pulse"].data[1]
    old = key.co.copy()
    key.co.x += 0.002
    reject(lambda: sample(context, *pair, previous=rig), "bind source changed")
    key.co = old
    # Inject failure in the last object and check cleanup of the other five too.
    with patch("native_stockings.oracle", return_value=items):
        row = items[-1]["vertices"][-1]
        old = row["status"]
        row["status"] = {"state": "unavailable"}
        reject(lambda: attach(context, *pair, bridge), "missing attachment")
        row["status"] = old


def generated():
    return [bpy.data.objects[f"RS reference {s} LOD{i}"]
            for s in ("left", "right") for i in range(3)]


def verify_sources(items, rig):
    # Reconstruct weights directly from body corners independently of LBS.
    mesh = rig["bind_mesh"]
    for item in items:
        if item["lod"] == 0:
            base = item
        for root, row in zip(item["roots"], item["vertices"], strict=True):
            assert row == base["vertices"][root]
            ref = row["provenance"]
            start = 3 * ref["source_triangle"]
            assert ref["source_vertices"] == mesh["indices"][start:start+3]
            assert abs(sum(ref["barycentric"])-1) < 1e-6
            weights = {}
            for vi, factor in zip(ref["source_vertices"], ref["barycentric"], strict=True):
                assert mesh["vertex_sides"][vi] == item["side"] and factor >= -1e-9
                for w in rig["vertex_influences"][vi]:
                    uid = w["joint_id"]
                    weights[uid] = weights.get(uid, 0) + w["weight"] * max(factor, 0)
            total = sum(weights.values())
            assert len(weights) == 8
            assert all(abs(weights[w["joint_id"]]/total - w["weight"]) < 1e-9
                       for w in row["influences"])


def run():
    pair, names = reference()
    body, arm, semantic, manifest = pair
    body.select_set(True)
    arm.select_set(True)
    original = set(context.selected_objects)
    assert original == {body, arm}
    probe, _ = sample(context, *pair)
    objects, rig, items = attach(context, *pair, bridge)
    assert rig == probe["rig"] and original == set(context.selected_objects)
    reject(lambda: attach(context, *pair, bridge), "existing garment")
    for obj in objects:
        mesh = obj.data
        bpy.data.objects.remove(obj, do_unlink=True)
        bpy.data.meshes.remove(mesh)
    negative_controls(pair, rig, items)
    verify_sources(items, rig)
    operator = register_reference_operator(semantic, manifest, bridge)
    try:
        arm.select_set(False)
        assert not bpy.ops.reachin.attach_reference.poll()
        arm.select_set(True)
        assert bpy.ops.reachin.attach_reference() == {"FINISHED"}
        objects = generated()
        objects[0].name = "Renamed"
        assert bpy.ops.reachin.attach_reference() == {"CANCELLED"}
        objects[0].name = "RS reference left LOD0"
    finally:
        bpy.utils.unregister_class(operator)
    assert items == oracle(bridge, probe)
    assert len(bpy.data.armatures) == 1 and len(bpy.data.objects) == 8
    assert set(context.selected_objects) == original
    for obj in objects:
        assert obj.hide_get() == bool(obj["rs_lod"])
        obj.hide_set(False)
    neutral = check(pair, objects, rig, "neutral")
    for index in (4, 15):
        bone = arm.pose.bones[names[index]]
        bone.rotation_mode = "XYZ"
        bone.rotation_euler.x = 0.48 if index == 4 else -0.29
        flex = check(pair, objects, rig, names[index])
        for i in range(6):
            assert (flex[i] == neutral[i]) == (i >= 3 and index == 4)
    body.data.shape_keys.key_blocks["pulse"].value = 0.65
    combined = check(pair, objects, rig, "combined")
    assert all(a != b for a, b in zip(combined, flex, strict=True))
    path = str(output / "stockings.blend")
    for obj in objects:
        obj.hide_set(bool(obj["rs_lod"]))
    bpy.ops.wm.save_as_mainfile(filepath=path)
    bpy.ops.wm.open_mainfile(filepath=path)
    scene = bpy.data.objects
    pair = scene["Surface"], scene["Control"], semantic, manifest
    objects = generated()
    for obj in objects:
        assert obj.hide_get() == bool(obj["rs_lod"])
        obj.hide_set(False)
    assert check(pair, objects, rig, "reopened") == combined
    for index in (4, 15):
        pair[1].pose.bones[names[index]].rotation_euler.x = 0
    shape = pair[0].data.shape_keys.key_blocks["pulse"]
    assert all(a != b for a, b in zip(check(pair, objects, rig, "shape"), neutral, strict=True))
    shape.value = 0
    assert check(pair, objects, rig, "return") == neutral


if __name__ == "__main__":
    if not __debug__ or not bpy.app.background or bpy.data.filepath:
        raise RuntimeError("requires fresh background Blender with assertions")
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    output.mkdir(parents=True, exist_ok=False)
    run()
    print("Blender native stockings PASS")
