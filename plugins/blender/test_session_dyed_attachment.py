"""Compare the installed combined session+dye route to both existing native routes."""
from copy import deepcopy
import math
import json
import shutil
from unittest.mock import patch

import bpy

import test_dyed_native_attachment_addon as dye
from test_native_attachment_addon import inventory, source_snapshot

BASE = "BaseColor (sRGB, linear A)"


def _json(value):
    # Compare Blender-native tuples and the same data serialized to a separate oracle.
    return json.loads(json.dumps(value, allow_nan=False))


def _packed(obj):
    result = {}

    def walk(tree, prefix):
        for node in tree.nodes:
            label = prefix + "/" + (node.label or node.name)
            if node.type == "GROUP":
                walk(node.node_tree, label)
            if node.type == "TEX_IMAGE":
                image = node.image
                assert image is not None and image.packed_file is not None
                assert label not in result
                result[label] = {
                    "size": list(image.size), "colorspace": image.colorspace_settings.name,
                    "sha256": dye.sha(image.packed_file.data),
                }

    walk(obj.active_material.node_tree, "")
    return result


def _pose_readback(obj, body, arm, names):
    pulse = body.data.shape_keys.key_blocks["pulse"]
    knee = arm.pose.bones[names[4]]
    initial_mode = knee.rotation_mode
    original_euler, original_quat = knee.rotation_euler.copy(), knee.rotation_quaternion.copy()
    original_axis, initial_pulse = tuple(knee.rotation_axis_angle), pulse.value
    neutral = dye.world(obj)
    try:
        knee.rotation_mode = "XYZ"
        knee.rotation_euler.x = 0.35
        pulse.value = 0.4
        posed = dye.world(obj)
        assert max(math.dist(a, b) for a, b in zip(neutral, posed, strict=True)) > 0.02
    finally:
        knee.rotation_mode = initial_mode
        knee.rotation_euler, knee.rotation_quaternion = original_euler, original_quat
        knee.rotation_axis_angle = original_axis
        pulse.value = initial_pulse
        bpy.context.view_layer.update()
    assert max(math.dist(a, b) for a, b in zip(neutral, dye.world(obj), strict=True)) <= 1e-7
    return _json((neutral, posed))


def _readback(obj, body, arm, names):
    assert obj["reachin_native_attachment_source"] == body
    assert len(obj.modifiers) == 1 and obj.modifiers[0].object == arm
    assert all(abs(sum(g.weight for g in v.groups) - 1) <= 1e-6 for v in obj.data.vertices)
    return {
        "native": json.loads(obj["reachin_native_attachment"]),
        "dyed": json.loads(obj["reachin_native_dyed_attachment"]),
        "signature": _json(dye.data_signature(obj)),
        "pose": _pose_readback(obj, body, arm, names),
        "packed": _packed(obj),
        "base": dye.sha(dye.image_data(obj, BASE)),
    }


def _left():
    obj, = [o for o in bpy.context.scene.objects if o.get("reachin_attachment_side") == "left"]
    return obj


def _pose_equal(a, b):
    for x, y in zip(a, b, strict=True):
        assert max(math.dist(p, q) for p, q in zip(x, y, strict=True)) <= 1e-7


def _same_readback(a, b):
    assert {k: v for k, v in a.items() if k != "pose"} == {k: v for k, v in b.items() if k != "pose"}
    _pose_equal(a["pose"], b["pose"])


def _verify_session(obj, expected, body_session):
    class Labels(list):
        def box(self):
            return self

        def label(self, *, text, **kwargs):
            self.append(text)

    receipt = json.loads(obj[body_session.PROPERTY])
    assert receipt == expected
    assert receipt["schema"] == body_session.DYED_SCHEMA and receipt["selected_side"] == "left"
    assert receipt["native_attachment_sha256"] == dye.sha(obj["reachin_native_attachment"].encode())
    assert receipt["dyed_attachment_sha256"] == dye.sha(obj["reachin_native_dyed_attachment"].encode())
    labels = Labels()
    body_session.draw_session(labels, obj)
    assert "Retained dye · left" in labels
    assert "Edit edit-left-knee · author-left-knee" in labels
    assert "Edit edit-right-toe · author-right-toe" in labels
    # The author-marker UI must not silently accept an unrelated dye receipt.
    current = obj["reachin_native_dyed_attachment"]
    try:
        obj["reachin_native_dyed_attachment"] = "{}"
        bad = Labels()
        body_session.draw_session(bad, obj)
        assert bad == ["Unreadable saved markers"]
    finally:
        obj["reachin_native_dyed_attachment"] = current


def create(out, body, arm, names, semantic, rig, binding, lib):
    from reachin_stockings import abi, body_session, materials, native_attachment as native

    # The existing two separate plain session outputs have already passed their
    # original checks and been saved in session.blend.
    left = _left()
    plain_session = json.loads(left[body_session.PROPERTY])
    right = next(o for o in bpy.context.scene.objects if o.get("reachin_attachment_side") == "right")
    right_session = right[body_session.PROPERTY]
    right_material = right.active_material
    right_packed = _packed(right)
    dye.tidy(left, materials)

    # Separate existing dyed native attachment uses the same explicitly authored
    # corrected semantic in host coordinates, not an inferred or refitted chart.
    corrected = deepcopy(json.loads((out / "expected.json").read_bytes()))
    for marker in corrected["markers"]:
        x, y, z = marker["witness"]["source_position"]
        marker["witness"]["source_position"] = [x, -z, y]
    corrected["frame"] = semantic["frame"]
    good, _, doc, source, cli_plain, cli_dyed = dye.fixture(body, corrected, rig)
    plain_glb, dyed_glb = dye.glb(cli_plain), dye.glb(cli_dyed)
    assert plain_glb[1:] == dyed_glb[1:]
    uncolored, colored = dye.rgba_png(plain_glb[0]), dye.rgba_png(dyed_glb[0])
    assert uncolored[3::4] == colored[3::4]
    changed = sum(uncolored[i:i+3] != colored[i:i+3] for i in range(0, len(colored), 4))
    assert changed > 5000

    settings = bpy.context.scene.reachin_stockings
    prior_axis = settings.micro_knit_axis
    settings.micro_knit_axis = False
    original = source_snapshot(body, arm)
    assert dye.bind(good) == {"FINISHED"}
    separate = _left()
    separate_readback = _readback(separate, body, arm, names)
    assert body_session.PROPERTY not in separate
    assert separate_readback["base"] == dye.sha(colored)
    dye.tidy(separate, materials)
    assert source_snapshot(body, arm) == original

    # Match the plain-session control to the exact product-resolved recipe;
    # never assume migration preserves every host look/export parameter.
    legacy_recipe, legacy_mode = settings.recipe_json, settings.use_exact_recipe_json
    settings.recipe_json = json.dumps(separate_readback["dyed"]["recipe"])
    settings.use_exact_recipe_json = True
    try:
        assert bpy.ops.reachin.attach_session_stocking(
            side="LEFT", filepath=str(out / "session.json"),
            binding_path=str(out / "binding.json")) == {"FINISHED"}
        plain = _left()
        assert plain.get("reachin_native_dyed_attachment") is None
        assert json.loads(plain[body_session.PROPERTY]) == plain_session
        assert json.loads(plain[native.ATTACHMENT_PROP]) == separate_readback["native"]
        assert _json(dye.data_signature(plain)) == separate_readback["signature"]
        _pose_equal(_pose_readback(plain, body, arm, names), separate_readback["pose"])
        assert dye.image_data(plain, BASE) == uncolored
        assert {k:v for k,v in _packed(plain).items() if not k.endswith("/" + BASE)} == {
            k:v for k,v in separate_readback["packed"].items() if not k.endswith("/" + BASE)}
        dye.tidy(plain, materials)
    finally:
        settings.recipe_json = legacy_recipe
        settings.use_exact_recipe_json = legacy_mode
    assert source_snapshot(body, arm) == original

    # Both source inputs must be regular siblings of the same combined manifest,
    # not paths selected by retained .blend metadata or by the dye declaration.
    directory = good.parent
    shutil.copyfile(out / "body.obj", directory / "body.obj")
    shutil.copyfile(out / "host.json", directory / "host.json")
    combined = dict(binding, schema=body_session.DYED_SCHEMA, **{
        key: doc[key] for key in ("wardrobe", "leg_overrides", "dye")
    })
    manifest = dye.write(directory / "session-dyed.json", combined)
    bad = directory / "bad-session-dyed.json"
    plain_binding = out / "binding.json"
    session_file = out / "session.json"
    count = lib.reachin_live_handle_count()

    def operation(*, binding_path=manifest, session=session_file, dyed=True):
        return bpy.ops.reachin.attach_session_stocking(
            side="LEFT", filepath=str(session), binding_path=str(binding_path), dyed=dyed)

    def snapshot():
        return (inventory(), source_snapshot(body, arm), lib.reachin_live_handle_count(),
                dict(body.data.items()), dict(arm.data.items()), settings.recipe_json,
                settings.use_exact_recipe_json, settings.micro_knit_axis, right.active_material,
                right[body_session.PROPERTY])

    def reject(reason, **kwargs):
        original = snapshot()
        try:
            operation(**kwargs)
        except RuntimeError as exc:
            assert reason in str(exc), (reason, str(exc))
        else:
            raise AssertionError(reason)
        assert original == snapshot(), reason
        print("SESSION_DYED_REJECT", reason, flush=True)

    reject("session binding manifest", binding_path=plain_binding)
    reject("session binding manifest", dyed=False)
    before = snapshot()
    try:
        dye.bind(manifest)
    except RuntimeError as exc:
        assert "invalid binding manifest schema" in str(exc), str(exc)
    else:
        raise AssertionError("ordinary native dye accepted a session manifest")
    assert before == snapshot()
    print("SESSION_DYED_REJECT ordinary native rejects combined manifest", flush=True)
    reject("session binding manifest", binding_path=dye.write(bad, dict(combined, semantic=corrected)))
    reject("session binding manifest", binding_path=dye.write(bad, dict(combined, placement={})))
    reject("session SHA-256 mismatch", session=out / "left.json")
    reject("revision mismatch", binding_path=dye.write(bad, dict(combined, rig=dict(rig, rig_revision=99))))

    wrong_side = deepcopy(combined)
    for entry in wrong_side["leg_overrides"]["sides"]:
        entry["state"] = "enabled" if entry["side"] == "right" else "disabled"
    reject("selected side mismatch", binding_path=dye.write(bad, wrong_side))

    # Reject a replayed author correction whose witness no longer lies on the
    # selected real host mesh. Both basis and relative pose target are changed.
    index = next(v.index for v in body.data.vertices
                 if math.dist(v.co, (0.14907, -0.11391, 0.56512)) < 1e-6)
    def points():
        return [body.data.vertices[index], *(k.data[index] for k in body.data.shape_keys.key_blocks)]

    rest = [p.co.copy() for p in points()]
    try:
        for p in points():
            p.co.x += 0.002
        body.data.update()
        bpy.context.view_layer.update()
        reject("missing or ambiguous host marker: left knee")
    finally:
        # A depsgraph update can invalidate RNA mesh/KeyBlock element handles.
        # Reacquire them, as in the original plain session negative fixture.
        for p, co in zip(points(), rest, strict=True):
            p.co = co
        body.data.update()
        bpy.context.view_layer.update()
    assert source_snapshot(body, arm) == original

    changed_session = deepcopy(json.loads(session_file.read_bytes()))
    changed_session["corrections"][0]["change"]["replacement"]["source_position"] = [0.14907, 0.57512, 0.11391]
    changed_file = dye.write(out / "bad-dyed-session.json", changed_session)
    reject("surface vertex", binding_path=dye.write(bad, dict(
        combined, session_sha256=dye.sha(changed_file.read_bytes()))), session=changed_file)
    reject("document SHA-256 mismatch", binding_path=dye.write(bad, dict(
        combined, dye=dict(combined["dye"], document_sha256="0"*64))))
    mask = source.with_name(separate_readback["dyed"]["dye_layers"]["resources"][0]["file"])
    data = mask.read_bytes()
    try:
        mask.write_bytes(data + b"changed")
        reject("PNG SHA-256 mismatch")
    finally:
        mask.write_bytes(data)

    original_graph = native._validate_dyed_graph

    def fault(*args):
        original_graph(*args)
        raise ValueError("session dyed graph fault")

    with patch.object(native, "_validate_dyed_graph", side_effect=fault):
        reject("session dyed graph fault")

    # A retained dyed product is the only garment recipe authority. The
    # user's uncolored editor recipe is neither required nor overwritten.
    previous_recipe, previous_mode = settings.recipe_json, settings.use_exact_recipe_json
    settings.use_exact_recipe_json = False
    settings.recipe_json = ""
    actual_generator = abi.generate_dyed_native_attachment
    captured = []

    def audit(library, request, probe, side):
        assert side == "left" and probe["semantic"] == corrected
        assert request["dye_layers_sha256"] == combined["dye"]["document_sha256"]
        assert request["wardrobe"] == combined["wardrobe"]
        assert request["leg_overrides"] == combined["leg_overrides"]
        captured.append(side)
        return actual_generator(library, request, probe, side)

    try:
        before = snapshot()
        with patch.object(abi, "generate_dyed_native_attachment", audit):
            assert operation() == {"FINISHED"}
        after = snapshot()
        assert after[1:] == before[1:] and after[0] != before[0]
        assert captured == ["left"] and lib.reachin_live_handle_count() == count
    finally:
        settings.recipe_json = previous_recipe
        settings.use_exact_recipe_json = previous_mode
        settings.micro_knit_axis = prior_axis

    left = _left()
    actual = _readback(left, body, arm, names)
    _same_readback(actual, separate_readback)
    assert right[body_session.PROPERTY] == right_session and right.active_material == right_material
    assert _packed(right) == right_packed
    assert source_snapshot(body, arm) == original
    expected = dict(plain_session, schema=body_session.DYED_SCHEMA, selected_side="left",
                    native_attachment_sha256=dye.sha(left[native.ATTACHMENT_PROP].encode()),
                    dyed_attachment_sha256=dye.sha(left["reachin_native_dyed_attachment"].encode()))
    _verify_session(left, expected, body_session)

    # Keep only the independent comparison oracles and saved .blend available
    # under their recorded names. No source input path survives cold reopen.
    dye.write(out / "expected-session-dyed.json", {
        "session": expected, "readback": separate_readback, "names": names,
        "changed_rgb_texels": changed, "right_session": right_session, "right_packed": right_packed,
    })
    assert bpy.ops.wm.save_as_mainfile(filepath=str(out / "session-dyed.blend")) == {"FINISHED"}
    for path in (directory, out / "source", cli_plain, cli_dyed):
        path.rename(out / ("offline-" + path.name))
    for name in ("body.obj", "host.json"):
        (out / name).rename(out / ("offline-" + name))
    print("SESSION_DYED_HOT_PASS", json.dumps({
        "changed_rgb_texels": changed, "vertices": len(left.data.vertices),
        "editor_recipe_unchanged": True, "session_schema": expected["schema"],
    }), flush=True)


def cold(out):
    from reachin_stockings import body_session

    assert all(not (out / name).exists() for name in ("session.json", "body.obj", "host.json", "retained", "source", "cli-plain", "cli-dye"))
    state = json.loads((out / "expected-session-dyed.json").read_bytes())
    assert bpy.ops.wm.open_mainfile(filepath=str(out / "session-dyed.blend")) == {"FINISHED"}
    left, body, arm = _left(), bpy.data.objects["Surface"], bpy.data.objects["Control"]
    _same_readback(_readback(left, body, arm, state["names"]), state["readback"])
    _verify_session(left, state["session"], body_session)
    right = next(o for o in bpy.context.scene.objects if o.get("reachin_attachment_side") == "right")
    assert right[body_session.PROPERTY] == state["right_session"] and _packed(right) == state["right_packed"]
    print("SESSION_DYED_COLD_PASS", len(left.data.vertices), state["changed_rgb_texels"], flush=True)
