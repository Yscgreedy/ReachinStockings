"""Synthetic fixtures only. Run in a disposable factory-startup Blender process."""
import copy
import hashlib
import json
import struct
import math
from pathlib import Path
import subprocess
import sys
import tempfile

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from native_source import FRAME, sample, topology

context = bpy.context
bridge = sys.argv[sys.argv.index("--") + 1]


def fixture(small):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    source = dict(mesh_id="probe", mesh_revision=3, neutral_pose_id="rest", neutral_pose_revision=2)
    unknown = dict(kind="unknown", reason="not_annotated")
    regions = "waist crotch hip knee ankle heel forefoot toe_region".split()
    semantic = dict(version=1, semantic_revision=4, source=source, frame=FRAME, pose="neutral_bind",
                    sides=[dict(side=s, foot=unknown) for s in ("left", "right")],
                    markers=[dict(id=dict(side=s, region=r), witness=unknown)
                             for s in ("left", "right") for r in regions])
    arm = bpy.data.objects.new("Control", bpy.data.armatures.new("Custom"))
    mesh = bpy.data.objects.new("Surface", bpy.data.meshes.new("Raw"))
    for obj in (arm, mesh):
        context.collection.objects.link(obj)
    for key, value in source.items():
        mesh.data["rs_" + key] = value
        if key.startswith("neutral"):
            arm.data["rs_" + key] = value
    mesh.data["rs_semantic_revision"] = 4
    arm.data["rs_rig_id"] = "synthetic"
    arm.data["rs_rig_revision"] = 7
    # Distinct origins. World bind points lie on either side of the sagittal plane.
    mesh.location = (0.03125, 0, 0.125)
    if not small:
        mesh.rotation_euler.x = 0.125
    arm.location = (0, 0, 0.0625)
    coords = [(x, y, z) for x in ([0.25] if small else [0.25, -0.25])
              for y, z in [(0, 0.5), (0.08, 0.16), (-0.22, 0.02)]]
    mesh.data.from_pydata(coords, [], [(0, 1, 2)] if small else [(0, 1, 2), (3, 4, 5)])
    context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="EDIT")
    names = [f"odd slot {17*i+3}" for i in range(2 if small else 17)]
    sides = ["center"] + (["left"] if small else ["left"] * 8 + ["right"] * 8)
    bones = arm.data.edit_bones
    for i, name in enumerate(names):
        b = bones.new(name)
        if i == 0:
            b.head, b.tail = (0, 0, 1), (0, 0, 1.2)
        else:
            j = (i-1) % 8
            x = 0.25 if sides[i] == "left" else -0.25
            b.head = (x, 0, 1 - 0.12*j)
            b.tail = (x, 0, 0.88 - 0.12*j)
            b.parent = bones[names[i-1 if j else 0]]
    bpy.ops.object.mode_set(mode="OBJECT")
    joint_sides = {}
    for i, name in enumerate(names):
        b = arm.data.bones[name]
        b["rs_id"], b["rs_side"] = f"id{i}", sides[i]
        joint_sides[b["rs_id"]] = sides[i]
        group = mesh.vertex_groups.new(name=name)
        if small:
            group.add([0, 1, 2], [0.25, 0.75][i], "REPLACE")
        elif i:
            start = 0 if i <= 8 else 3
            group.add(list(range(start, start+3)),
                      (0.3 if i % 8 == 0 else 0.1), "REPLACE")
    mesh.shape_key_add(name="Basis")
    key = mesh.shape_key_add(name="pulse")
    key.value = 0
    key.data[2].co.y -= 0.03125
    mod = mesh.modifiers.new(name="Skin", type="ARMATURE")
    mod.object = arm
    manifest = dict(rig_id="synthetic", rig_revision=7, joint_sides=joint_sides,
                    vertex_sides=["left"]*3 + ([] if small else ["right"]*3),
                    topology_sha256=topology(mesh.data)[1])
    return mesh, arm, semantic, manifest, names


def check(pair, label, previous=None):
    context.view_layer.update()
    probe, actual = sample(context, *pair, previous=previous)
    out = subprocess.run([bridge], input=json.dumps(probe), text=True, capture_output=True)
    assert out.returncode == 0, out.stderr
    result = json.loads(out.stdout)
    rig = probe["rig"]
    assert result["checked_corners"] == len(rig["bind_mesh"]["indices"])
    error = max(math.dist(a, b) for a, b in zip(actual, result["positions"], strict=True))
    norm = max(abs(sum(w["weight"] for w in row)-1) for row in rig["vertex_influences"])
    assert error <= 1e-5 and norm <= 1e-6, (error, norm)
    # Isolate a hypothetical final float32 store from actual host readback.
    rounded = [struct.unpack("<3f", struct.pack("<3f", *p)) for p in result["positions"]]
    storage = max(math.dist(a, b) for a, b in zip(rounded, result["positions"], strict=True))
    print("NATIVE_SOURCE", json.dumps(dict(
        case=label, digest=result["digest"], source=result["positions"], actual=actual,
        depsgraph_m=error, norm=norm, f32_store_m=storage), allow_nan=False), flush=True)
    return rig, actual, result["digest"]


def negatives(pair):
    mesh, arm, semantic, manifest = pair

    probe, _ = sample(context, *pair)
    for field, bad in [("semantic_revision", 8), ("expected_topology", "0"*64)]:
        invalid = copy.deepcopy(probe)
        invalid[field] = bad
        out = subprocess.run([bridge], input=json.dumps(invalid), text=True, capture_output=True)
        assert out.returncode != 0 and not out.stdout and "Error:" in out.stderr, out

    def refuse(reason, previous=None):
        context.view_layer.update()
        before = (mesh.matrix_world.copy(), arm.matrix_world.copy(), mesh.data, arm.data,
                  [v.co[:] for v in mesh.data.vertices], list(mesh.modifiers))
        try:
            sample(context, *pair, previous=previous)
        except ValueError as e:
            assert str(e) == reason, e
        else:
            raise AssertionError(reason)
        assert before == (mesh.matrix_world, arm.matrix_world, mesh.data, arm.data,
                          [v.co[:] for v in mesh.data.vertices], list(mesh.modifiers))

    # Keep the current manifest valid. Only the older snapshot differs.
    for field in ("bind", "weights", "topology"):
        stale = copy.deepcopy(probe["rig"])
        bind = stale["bind_mesh"]
        if field == "bind":
            bind["positions"][0][0] += 0.01
        elif field == "weights":
            row = stale["vertex_influences"][0]
            row[0]["weight"] += 0.025
            row[1]["weight"] -= 0.025
        else:
            indices = bind["indices"]
            indices[0], indices[1] = indices[1], indices[0]
            bind["topology_sha256"] = hashlib.sha256(
                struct.pack("<QQ", len(bind["positions"]), len(indices))
                + struct.pack(f"<{len(indices)}I", *indices)).hexdigest()
        refuse("bind source changed", stale)

    mesh.scale.x = 2
    refuse("non-rigid transform")
    mesh.scale.x = 1
    mod = mesh.modifiers.new("Extra", "SMOOTH")
    refuse("unsupported stack")
    mesh.modifiers.remove(mod)
    mesh.modifiers[0].use_deform_preserve_volume = True
    refuse("unsupported modifier")
    mesh.modifiers[0].use_deform_preserve_volume = False
    group = mesh.vertex_groups[1]
    name = group.name
    group.name = "absent"
    refuse("missing deform bone")
    group.name = name
    group.add([0], 0.2, "REPLACE")
    refuse("weight normalization")
    group.add([0], 0.1, "REPLACE")
    for obj, key, bad, reason in [
        (arm.data.bones[name], "rs_side", "right", "joint side mismatch"),
        (arm.data.bones[name], "rs_id", "lost", "missing or duplicate joint"),
        (manifest["vertex_sides"], 0, "right", "cross-side influence"),
        (manifest, "topology_sha256", "0"*64, "topology mismatch"),
        (semantic, "semantic_revision", 9, "revision mismatch"),
        (arm.data, "rs_rig_revision", 8, "revision mismatch"),
        (mesh.data, "rs_mesh_revision", 2, "revision mismatch"),
    ]:
        old = obj[key]
        obj[key] = bad
        refuse(reason)
        obj[key] = old


def run(small):
    mesh, arm, semantic, manifest, names = fixture(small)
    pair = (mesh, arm, semantic, manifest)
    rig, rest, digest = check(pair, "two-neutral" if small else "neutral")
    assert len(rig["joints"]) == len(names)
    assert len(rig["vertex_influences"][0]) == (2 if small else 8)
    delta = rig["shape_targets"][0]["deltas"][0]["position_delta"]
    angle = 0 if small else 0.125
    expected = [0, -math.sin(angle) / 32, math.cos(angle) / 32]
    assert math.dist(delta, expected) < 1e-7
    if small:
        arm.pose.bones[names[1]].location.x = 0.08
        _, moved, _ = check(pair, "two-bone", rig)
        assert math.dist(moved[0], [0.28125 + 0.75*0.08, 0.625, 0]) < 1e-6, moved
        return

    negatives(pair)
    key = mesh.data.shape_keys.key_blocks["pulse"]
    key.value = 0.5
    context.view_layer.update()
    try:
        sample(context, *pair)
    except ValueError as exc:
        assert str(exc) == "unsupported or active shape"
    else:
        raise AssertionError("active shape accepted as neutral")
    _, shaped, _ = check(pair, "shape", rig)
    assert math.dist(shaped[2], [x + d / 2 for x, d in zip(rest[2], expected)]) < 1e-6
    for label, index, angle, affected, fixed in [
        ("knee", 4, 1.45, 2, 5), ("ankle", 7, -0.6, 2, 5), ("opposite", 12, -1.2, 5, 2),
    ]:
        pb = arm.pose.bones[names[index]]
        pb.rotation_mode = "XYZ"
        pb.rotation_euler.x = angle
        _, moved, _ = check(pair, label, rig)
        assert math.dist(moved[affected], shaped[affected]) > 0.01
        assert math.dist(moved[fixed], shaped[fixed]) < 1e-6
        pb.rotation_euler.x = 0
    key.value = 0
    assert check(pair, "return") == (rig, rest, digest)
    with tempfile.TemporaryDirectory() as tmp:
        path = str(Path(tmp) / "probe.blend")
        bpy.ops.wm.save_as_mainfile(filepath=path)
        bpy.ops.wm.open_mainfile(filepath=path)
        reopened = (bpy.data.objects["Surface"], bpy.data.objects["Control"], semantic, manifest)
        assert check(reopened, "reopen") == (rig, rest, digest)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("native source checks require Python assertions")
    assert bpy.app.background and not bpy.data.filepath
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    run(True)
    run(False)
    print("Blender native source PASS")
