"""Installed ZIP session regression. Run create and cold in separate disposable Blender 5.3 processes."""
from copy import deepcopy
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
from unittest.mock import patch

import bpy

HERE = Path(__file__).resolve().parent
START = sys.argv.index("--") + 1
BRIDGE, OUT, LIB, CLI = map(Path, sys.argv[START:START + 4])
PHASE = sys.argv[START + 4]
del sys.argv[START + 3:]
before = sys.path[:]
sys.path.insert(0, str(HERE))
try:
    from test_native_attachment_addon import ROOT, inventory, reference, source_snapshot
finally:
    sys.path[:] = before


def write(name, value):
    path = OUT / name
    path.write_text(json.dumps(value, allow_nan=False), encoding="utf-8")
    return path


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def prepare(semantic, rig):
    # The test rig is synthetic, with explicit mesh and neutral pose IDs.
    doc = json.loads((ROOT / "validation/body-semantic-v1/cc0_witnesses.json").read_bytes())[0]["semantic"]
    doc.update(source=semantic["source"], semantic_revision=2)
    write("base.json", doc)
    write("host.json", dict(source=doc["source"], input=dict(orientation="y_up_positive_z", units="m")))
    shutil.copyfile(ROOT / "crates/reachin-body/assets/mannequins/cc0_female_lower.obj", OUT / "body.obj")
    for i, (index, label, xyz) in enumerate((
        (3, "left-knee", [0.14907, 0.56512, 0.11391]),
        (15, "right-toe", [-0.18605, 0.01224, 0.19084]),
    )):
        marker = doc["markers"][index]
        new = dict(kind="authored", source_position=xyz, record_id="author-" + label)
        write("edit.json", [dict(version=1, source=doc["source"], from_revision=2+i,
              to_revision=3+i, record_id="edit-" + label,
              change=dict(target="marker", id=marker["id"], expected=marker["witness"], replacement=new))])
        marker["witness"] = new
        result = subprocess.run([CLI, "append" if i else "save", "body.obj", "host.json",
                                 "left.json" if i else "base.json", "edit.json",
                                 "session.json" if i else "left.json"],
                                cwd=OUT, check=True, capture_output=True, timeout=30)
        doc["semantic_revision"] += 1
        assert json.loads(result.stdout)["document"] == doc
    binding = dict(schema="reachin-blender-session-bind.v1", rig=rig, host="host.json",
                   body="body.obj", session_sha256=sha(OUT / "session.json"))
    write("binding.json", binding)
    write("expected.json", doc)
    return binding


def operation(side, session="session.json", binding="binding.json"):
    return bpy.ops.reachin.attach_session_stocking(
        side=side, filepath=str(OUT / session), binding_path=str(OUT / binding))


def verify():
    from reachin_stockings.body_session import draw_session

    class Labels(list):
        def box(self):
            return self

        def label(self, *, text, **kwargs):
            self.append(text)

    body, arm = bpy.data.objects["Surface"], bpy.data.objects["Control"]
    doc = json.loads((OUT / "expected.json").read_bytes())
    expected = json.loads((OUT / "binding.json").read_bytes())
    objects = {o["reachin_attachment_side"]: o for o in bpy.context.scene.objects
               if "reachin_body_session" in o}
    assert set(objects) == {"left", "right"} and len(bpy.data.armatures) == 1
    for side, obj in objects.items():
        labels = Labels()
        draw_session(labels, obj)
        assert "Edit edit-left-knee · author-left-knee" in labels
        assert "Edit edit-right-toe · author-right-toe" in labels
        receipt = json.loads(obj["reachin_body_session"])
        assert receipt["document"] == doc and receipt["session_sha256"] == expected["session_sha256"]
        assert [c["record_id"] for c in receipt["corrections"]] == ["edit-left-knee", "edit-right-toe"]
        assert json.loads(obj["reachin_native_attachment"])["semantic_revision"] == 4
        assert obj["reachin_native_attachment_source"] == body and obj.modifiers[0].object == arm
        assert len(obj.data.vertices) and obj.data.materials[0]["reachin_managed"]
        assert all(abs(sum(g.weight for g in v.groups)-1) <= 1e-6 for v in obj.data.vertices)
        errors = []
        for marker, point in zip(doc["markers"], receipt["imported_markers"], strict=True):
            assert marker["id"] == point["id"]
            x, y, z = marker["witness"]["source_position"]
            assert math.dist([x,y,z], point["position_m"]) <= 1e-8
            errors.append(min(math.dist(v.co, (x, -z, y)) for v in body.data.vertices))
        assert len(errors) == 16 and max(errors) <= 1e-5
        print("SESSION_READBACK", PHASE, side, len(obj.data.vertices), max(errors), flush=True)


def create():
    (body, arm, semantic, rig), _ = reference()
    OUT.mkdir(parents=True, exist_ok=False)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, body_session
    installed = Path(body_session.__file__).resolve().parent
    assert installed.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    assert sha(installed / "body_session.py") == sha(HERE / "reachin_stockings/body_session.py")
    lib, path, _ = abi.load_library()
    assert path.is_relative_to(installed) and sha(path) == sha(LIB)
    prefs = bpy.context.preferences.addons["reachin_stockings"].preferences
    binding = prepare(semantic, rig)
    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_bytes())
    recipe["silhouette"].update(cut_type="over_knee", s_end=0.62, open_toe=True, thigh_squish=0.0)
    recipe["export"].update(fit_basis="target_neutral", macro_resolution=256, micro_resolution=64)
    assert bpy.ops.reachin.load_recipe_json(filepath=str(write("recipe.json", recipe))) == {"FINISHED"}
    body.select_set(True)
    arm.select_set(True)
    assert bpy.ops.reachin.attach_session_stocking.poll()

    def snapshot():
        return (inventory(), source_snapshot(body, arm), lib.reachin_live_handle_count(),
                bpy.context.scene.reachin_stockings.recipe_json,
                dict(body.data.items()), dict(arm.data.items()))

    def reject(reason, **kw):
        original = snapshot()
        try:
            result = operation("LEFT", **kw)
        except RuntimeError as exc:
            assert reason in str(exc), (reason, str(exc))
        else:
            raise AssertionError((result, reason))
        assert snapshot() == original, reason
        print("SESSION_REJECT", reason, flush=True)

    reject("trusted reachin-body-session")
    prefs.body_session_cli = str(CLI)
    reject("local regular", session="missing.json")
    reject("SHA-256 mismatch", session="left.json")
    for reason, change in [
        ("sibling", dict(body="../body.obj")),
        ("session binding manifest", dict(semantic=semantic)),
        ("revision mismatch", dict(rig=dict(rig, rig_revision=99))),
        ("expected exact Standard", dict(body="wrong.obj")),
    ]:
        (OUT / "wrong.obj").write_bytes((OUT / "body.obj").read_bytes() + b"\n")
        write("bad.json", dict(binding, **change))
        reject(reason, binding="bad.json")
    host = json.loads((OUT / "host.json").read_bytes())
    host["input"]["units"] = "cm"
    write("cm.json", host)
    write("bad.json", dict(binding, host="cm.json"))
    reject("axes or units changed", binding="bad.json")
    session = json.loads((OUT / "session.json").read_bytes())
    for reason, field, value in [("sagittal plane", "source_position", [-0.14907, 0.56512, 0.11391]),
                                 ("surface vertex", "source_position", [0.14907, 0.57512, 0.11391])]:
        bad = deepcopy(session)
        bad["corrections"][0]["change"]["replacement"][field] = value
        write("bad.json", dict(binding, session_sha256=sha(write("bad-session.json", bad))))
        reject(reason, session="bad-session.json", binding="bad.json")
    stale = deepcopy(session)
    stale["corrections"][0]["from_revision"] = 1
    write("bad.json", dict(binding, session_sha256=sha(write("bad-session.json", stale))))
    reject("stale or invalid semantic correction", session="bad-session.json", binding="bad.json")
    wrong = deepcopy(session)
    wrong["base"]["markers"][0]["witness"] = dict(
        kind="geometry_inferred", source_position=[0.12002, 1.0165, 0.02486],
        evidence=dict(method="external", method_id="test", record_id="inferred"))
    write("bad.json", dict(binding, session_sha256=sha(write("bad-session.json", wrong))))
    reject("explicit authored markers", session="bad-session.json", binding="bad.json")
    body.data["rs_semantic_revision"] = 3
    reject("revision mismatch")
    body.data["rs_semantic_revision"] = 4
    bpy.context.scene.unit_settings.scale_length = 0.01
    reject("unsupported frame")
    bpy.context.scene.unit_settings.scale_length = 1
    # Break just the corrected surface witness on the disposable neutral rig.
    index = next(v.index for v in body.data.vertices
                 if math.dist(v.co, (0.14907, -0.11391, 0.56512)) < 1e-6)
    def points():
        return [body.data.vertices[index], *(k.data[index] for k in body.data.shape_keys.key_blocks)]
    rest = [p.co.copy() for p in points()]
    for p in points():
        p.co.x += 0.002
    body.data.update()
    bpy.context.view_layer.update()
    reject("missing or ambiguous host marker: left knee")
    for p, co in zip(points(), rest, strict=True):
        p.co = co
    body.data.update()
    bpy.context.view_layer.update()
    from reachin_stockings import materials
    build = materials.on_stocking_generated

    def late_failure(*args, **kwargs):
        build(*args, **kwargs)
        raise ValueError("late material failure")

    with patch.object(materials, "on_stocking_generated", side_effect=late_failure):
        reject("late material failure")
    before = source_snapshot(body, arm)
    count = lib.reachin_live_handle_count()
    original = abi.generate_native_attachment
    captured = []

    def audit(library, text, probe, side):
        # Inspect the actual ABI call and delegate to the installed Rust library.
        expected = json.loads((OUT / "expected.json").read_bytes())
        for marker in expected["markers"]:
            x, y, z = marker["witness"]["source_position"]
            marker["witness"]["source_position"] = [x, -z, y]
        expected["frame"] = semantic["frame"]
        assert probe["semantic"] == expected
        captured.append(side)
        return original(library, text, probe, side)

    with patch.object(abi, "generate_native_attachment", audit):
        for side in ("LEFT", "RIGHT"):
            assert operation(side) == {"FINISHED"}
    assert captured == ["left", "right"]
    assert source_snapshot(body, arm) == before and lib.reachin_live_handle_count() == count
    reject("already exists")
    verify()
    assert bpy.ops.wm.save_as_mainfile(filepath=str(OUT / "session.blend")) == {"FINISHED"}
    (OUT / "session.json").rename(OUT / "offline.json")


def cold():
    assert not (OUT / "session.json").exists()
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    with patch.object(subprocess, "run", side_effect=AssertionError("unexpected process on reopen")):
        assert bpy.ops.wm.open_mainfile(filepath=str(OUT / "session.blend")) == {"FINISHED"}
        verify()


if __name__ == "__main__":
    assert bpy.app.version[:2] == (5, 3) and __debug__
    os.environ.pop("REACHIN_FFI_LIB", None)
    {"create": create, "cold": cold}[PHASE]()
    print("BLENDER53_BODY_SESSION_PASS", PHASE, flush=True)
