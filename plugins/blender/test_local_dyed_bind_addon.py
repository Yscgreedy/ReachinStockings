"""Run twice with separate factory-startup processes and the same output directory."""
import copy
import json
import os
from pathlib import Path
import runpy
import sys
from unittest.mock import patch

import bpy
from mathutils import Matrix

saved_path = list(sys.path)
sys.path.insert(0, str(Path(__file__).resolve().parent))
try:
    import test_dyed_native_attachment_addon as dye
    import test_local_dyed_pose as dyed_pose
    from test_local_bind_addon import check, pose
    from test_native_attachment_addon import BRIDGE, HERE, LIB, OUT, oracle, reference, source_snapshot
finally:
    sys.path[:] = saved_path

SCHEMA = "reachin-blender-local-dyed-bind.v1"
BASE = "BaseColor (sRGB, linear A)"
AXIS = "Knit axis (Non-Color)"


def garments():
    items = [o for o in bpy.context.scene.objects if "reachin_native_attachment" in o]
    by_side = {o["reachin_attachment_side"]: o for o in items}
    assert len(items) == len(by_side)
    return by_side


def verify(state, label, prediction):
    body, arm = bpy.data.objects["Surface"], bpy.data.objects["Control"]
    objects = garments()
    for side, obj in objects.items():
        assert json.loads(obj["reachin_local_bind"])["placement"] == state["placement"]
        receipt = json.loads(obj["reachin_native_dyed_attachment"])
        assert receipt == state["dye"][side]
        assert dye.sha(dye.image_data(obj, BASE)) == receipt["dye_layers"]["base_color_rgba8_sha256"]
        if side == "left":
            assert dye.sha(dye.image_data(obj, AXIS)) == receipt["micro_knit_axis_rgba8_sha256"]
        else:
            assert receipt["micro_knit_axis_rgba8_sha256"] is None
    return check(objects, body, arm, state["baseline"], state["predictions"][prediction],
                 label, schema=SCHEMA)


def create():
    OUT.mkdir(parents=True, exist_ok=False)
    pair, names = reference()
    body, arm, semantic, manifest = pair
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, native_attachment as native, materials
    addon = Path(native.__file__).resolve().parent
    lib, loaded, _ = abi.load_library()
    assert addon.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    assert loaded.is_relative_to(addon) and dye.sha(loaded.read_bytes()) == dye.sha(LIB.read_bytes())
    good, zero, doc, source, plain, colored = dye.fixture(body, semantic, manifest)
    baseline, dyed = dye.glb(plain), dye.glb(colored)
    assert baseline[1:] == dyed[1:]
    plain_pixels, pixels = dye.rgba_png(baseline[0]), dye.rgba_png(dyed[0])
    assert pixels != plain_pixels and pixels[3::4] == plain_pixels[3::4]
    right = copy.deepcopy(doc)
    for entry in right["leg_overrides"]["sides"]:
        entry["state"] = "enabled" if entry["side"] == "right" else "disabled"
    layers = json.loads(source.read_bytes())
    layers["layers"][0].update(scope="right")
    layers["layers"][0]["dye"]["color_linear_rgb"] = [0.12, 0.51, 0.26]
    other = dye.write(source.with_name("right.json"), layers)
    right["dye"].update(document=other.name, document_sha256=dye.sha(other.read_bytes()))
    right_file = dye.write(good.with_name("right-bind.json"), right)
    body.select_set(True)
    arm.select_set(True)
    bpy.context.view_layer.objects.active = body
    dye.configure_render(body)
    before = lib.reachin_live_handle_count()
    # World-origin controls are independent of the new placement branch.
    neutral, _ = native.sample(bpy.context, *pair)
    state = dict(names=names, baseline={}, predictions={}, dye={}, pid=os.getpid())
    for side, path in (("left", good), ("right", right_file)):
        _, _, request = native.load_dyed_manifest(str(path), side == "left")
        with abi.generate_dyed_native_attachment(lib, request, dict(neutral, version=1), side) as h:
            receipt = h.native_attachment_receipt()
            mesh = h.lod0_mesh()
            roots = [r["provenance"]["raw_vertex"] for r in receipt["binding"]["vertices"]]
            state["baseline"][side] = [{k: mesh[k] for k in ("positions", "indices", "uvs")}, roots]
            state["dye"][side] = receipt["dyed"]
            assert receipt["dyed"]["dye_layers"]["nonzero_dye_texels_in_cut_rows"] > 5000
    for label, angles in (("neutral", (0, 0, 0)), ("flex", (112, 96, 0.65))):
        pose(body, arm, names, *angles)
        probe, _ = native.sample(bpy.context, *pair, previous=neutral["rig"])
        state["predictions"][label] = {p["side"]: p for p in oracle(str(BRIDGE), probe) if p["lod"] == 0}
    pose(body, arm, names, 0, 0, 0)
    bpy.context.view_layer.update()
    transform = Matrix.Translation((1.25, -2.5, 0.375)) @ Matrix.Rotation(0.69, 4, "Z")
    for obj in bpy.context.scene.objects:
        if obj in (arm, body) or obj.type in ("CAMERA", "LIGHT"):
            obj.matrix_world = transform @ obj.matrix_world
    bpy.context.view_layer.update()
    placement = {k: [x for row in o.matrix_world for x in row]
                 for k, o in (("body_world", body), ("arm_world", arm))}
    state["placement"] = placement

    def placed(name, data):
        return dye.write(good.with_name(name), dict(data, schema=SCHEMA, placement=placement))

    left = placed("placed-left.json", doc)
    second = placed("placed-right.json", right)
    bad = good.with_name("bad.json")
    dye.reject(good, "LEFT", True, "exact neutral Standard reference", pair, lib)
    dye.reject(dye.write(bad, dict(doc, schema=SCHEMA)), "LEFT", True, "expected neutral placement", pair, lib)
    dye.reject(dye.write(bad, dict(doc, placement=placement)), "LEFT", True, "invalid binding manifest", pair, lib)
    for name in placement:
        stale = copy.deepcopy(placement)
        stale[name][3] += 0.01
        dye.reject(dye.write(bad, dict(doc, schema=SCHEMA, placement=stale)),
                   "LEFT", True, f"stale {name}", pair, lib)
    broken = dict(doc, dye=dict(doc["dye"], document_sha256="0"*64))
    dye.reject(placed("bad.json", broken), "LEFT", True, "document SHA-256 mismatch", pair, lib)
    dye.reject(left, "RIGHT", True, "selected side mismatch", pair, lib)
    original = source_snapshot(body, arm)
    assert dye.bind(placed("control.json", json.loads(zero.read_bytes())), axis=True) == {"FINISHED"}
    control = garments()["left"]
    assert dye.image_data(control, BASE) == plain_pixels
    signature = dye.data_signature(control)
    a = dye.render("zero")
    dye.tidy(control, materials)
    assert dye.bind(left, axis=True) == {"FINISHED"}
    obj = garments()["left"]
    assert dye.data_signature(obj) == signature and dye.image_data(obj, BASE) == pixels
    delta = dye.difference(a, dye.render("colored"))
    assert delta["changed_pixels"] > 30 and delta["max_linear_rgb"] > 0.01, delta
    original_graph = native._validate_dyed_graph

    def fail(*args):
        original_graph(*args)
        raise ValueError("placed graph fault")

    with patch.object(native, "_validate_dyed_graph", side_effect=fail):
        dye.reject(second, "RIGHT", False, "placed graph fault", pair, lib)
    assert garments() == {"left": obj} and dye.data_signature(obj) == signature
    assert dye.bind(second, side="RIGHT") == {"FINISHED"}
    assert source_snapshot(body, arm) == original and lib.reachin_live_handle_count() == before
    state["rest"] = verify(state, "neutral", "neutral")
    pose(body, arm, names, 112, 96, 0.65)
    state["posed"] = verify(state, "flex", "flex")
    assert all(state["rest"][s] != state["posed"][s] for s in garments())
    state["frame"] = dye.render("flex")
    dye.write(OUT / "state.json", state)
    assert bpy.ops.wm.save_as_mainfile(filepath=str(OUT / "placed-dyed.blend")) == {"FINISHED"}
    source.parent.rename(OUT / "archived-input")
    print("PLACED_DYED_CREATED", json.dumps(delta), flush=True)
    from reachin_stockings import pose_optics
    objs = garments()
    assert pose_optics.PROVENANCE in objs["left"], objs["left"].get(pose_optics.PROVENANCE + "_error")
    dyed_pose.check_hot(OUT, objs["left"], objs["right"], body, arm, names, pose_optics)


def cold():
    state = json.loads((OUT / "state.json").read_bytes())
    assert not (OUT / "retained").exists() and state["pid"] != os.getpid()
    assert "reachin_stockings" not in sys.modules
    bpy.ops.wm.open_mainfile(filepath=str(OUT / "placed-dyed.blend"))
    coords = verify(state, "cold", "flex")
    assert json.loads(json.dumps(coords)) == state["posed"]
    delta = dye.maxdelta(dye.render("cold"), state["frame"])
    assert delta <= 1e-6, delta
    body, arm = bpy.data.objects["Surface"], bpy.data.objects["Control"]
    pose(body, arm, state["names"], 0, 0, 0)
    assert json.loads(json.dumps(verify(state, "return", "neutral"))) == state["rest"]
    print("PLACED_DYED_COLD_PASS", delta, flush=True)
    assert bpy.ops.preferences.addon_install(filepath=str(OUT / "addon.zip"), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import pose_optics
    dyed_pose.check_cold(OUT, pose_optics, garments)


if __name__ == "__main__":
    if not __debug__ or not bpy.app.background or bpy.data.filepath:
        raise RuntimeError("requires a new background Blender process with assertions")
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    cold() if os.environ["RS_LOCAL_DYE_COLD"] == "1" else create()
