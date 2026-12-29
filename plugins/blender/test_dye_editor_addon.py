"""Installed Blender 5.3 ZIP, real scene RNA, native FFI and independent CLI replay."""
import json
import os
from pathlib import Path
import runpy
import sys

import bpy

HERE = Path(__file__).resolve().parent
before = list(sys.path)
sys.path.insert(0, str(HERE))
try:
    import test_dyed_native_attachment_addon as fixture
finally:
    sys.path[:] = before
OUT = fixture.OUT
ops = bpy.ops.reachin


def reject(operation, expected):
    try:
        status = operation()
    except RuntimeError as exc:
        assert expected in str(exc), exc
    else:
        assert status == {"CANCELLED"}, status
    print("REJECT", expected, flush=True)


def opened(path):
    assert ops.open_dye(filepath=str(path), side="left") == {"FINISHED"}
    return bpy.context.scene.reachin_dye


def save(path):
    bpy.context.scene.reachin_dye.output = str(path)
    assert ops.save_dye() == {"FINISHED"}
    return path / "binding.json"


def package(folder):
    return {p.name: fixture.sha(p.read_bytes()) for p in folder.iterdir() if p.is_file()}


def main():
    OUT.mkdir()
    pair, _ = fixture.reference()
    body, arm, semantic, rig = pair
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", fixture.LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, dye_editor, materials
    assert Path(dye_editor.__file__).resolve().is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    assert bpy.types.REACHIN_PT_dye_editor.is_registered
    lib, loaded, _ = abi.load_library()
    assert fixture.sha(loaded.read_bytes()) == fixture.sha(fixture.LIB.read_bytes())
    good, _, manifest, source, plain, original = fixture.fixture(body, semantic, rig)
    original_files = package(good.parent)
    body.select_set(True)
    arm.select_set(True)
    bpy.context.view_layer.objects.active = body
    bpy.context.scene.render.engine = "CYCLES"
    settings = bpy.context.scene.reachin_stockings
    recipe = (OUT / "source/recipe.json").read_text()
    settings.recipe_json = recipe
    settings.use_exact_recipe_json = True
    snapshot = fixture.source_snapshot(body, arm)
    inventory = fixture.inventory()
    draft = opened(good)
    assert draft.rows[0].layer_id == "bands"
    noop = save(OUT / "noop")
    assert json.loads((noop.parent / "layers.json").read_bytes()) == json.loads(source.read_bytes())
    assert ops.dye_row(index=0, action="COPY") == {"FINISHED"}
    copy_id = draft.rows[1].layer_id
    assert copy_id and copy_id != "bands"
    draft.rows[1].rgb = (0.0, 0.75, 0.125)
    draft.rows[1].weight = 0.75
    draft.rows[1].mirror_u = True
    assert ops.dye_row(index=1, action="UP") == {"FINISHED"}
    assert draft.rows[0].layer_id == copy_id
    revision = save(OUT / "edited")
    edited_files = package(revision.parent)
    saved = json.loads(revision.read_bytes())
    for key in ("semantic", "rig", "wardrobe", "leg_overrides"):
        assert manifest[key] == saved[key]
    assert saved["dye"]["document_sha256"] == edited_files["layers.json"]
    layers = json.loads((revision.parent / "layers.json").read_bytes())["layers"]
    assert [layer["id"] for layer in layers] == [copy_id, "bands"]
    assert layers[0]["transform"]["mirror_u"] and layers[0]["dye"]["weight"] == 0.75
    assert layers[1] == json.loads(source.read_bytes())["layers"][0]
    opened(good)
    draft = opened(revision)
    assert draft.rows[0].layer_id == copy_id and draft.rows[0].mirror_u
    assert package(save(OUT / "replay").parent) == edited_files
    draft.output = str(OUT / "edited")
    reject(ops.save_dye, "File exists")
    draft.output = str(OUT / "bad")
    draft.rows[1].layer_id = copy_id
    reject(ops.save_dye, "duplicate layer")
    assert not (OUT / "bad").exists()
    draft.rows[1].layer_id = "bands"
    bad = fixture.write(OUT / "replay" / "stale.json", dict(saved, dye=dict(
        saved["dye"], document_sha256="a"*64)))
    reject(lambda: ops.open_dye(filepath=str(bad), side="left"), "Changed or oversized")
    assert draft.rows[0].layer_id == copy_id
    replay = OUT / "replay/binding.json"
    fixture.write(replay, dict(saved, dye=dict(saved["dye"], filter="center")))
    reject(ops.save_dye, "Source changed")
    reject(ops.attach_saved_dye, "Source changed")
    replay.write_bytes(revision.read_bytes())
    png = next((OUT / "replay").glob("*.png"))
    png.write_bytes(b"broken")
    reject(ops.save_dye, "Changed or oversized")
    assert not (OUT / "bad").exists()
    assert package(good.parent) == original_files and package(revision.parent) == edited_files
    assert settings.recipe_json == recipe and fixture.inventory() == inventory
    assert fixture.source_snapshot(body, arm) == snapshot
    draft = opened(revision)
    for row in draft.rows:
        row.enabled = False
    off = save(OUT / "off")
    assert not any(row.enabled for row in opened(off).rows)
    uncolored = fixture.rgba_png(fixture.glb(plain)[0])
    colored = fixture.rgba_png(fixture.glb(original)[0])
    cli = OUT / "cli-edited"
    fixture.invoke("single-leg", "--wardrobe", OUT / "source/wardrobe.json", "--overrides",
                   OUT / "source/overrides.json", "--dye-layers", revision.parent / "layers.json",
                   "--dye-filter", "area", "--out", cli)
    expected = fixture.rgba_png(fixture.glb(cli)[0])
    assert expected != colored and expected[3::4] == colored[3::4] == uncolored[3::4]
    for path, oracle in ((off, uncolored), (revision, expected)):
        draft = opened(path)
        assert ops.attach_saved_dye() == {"FINISHED"}
        obj, = [o for o in bpy.context.scene.objects if "reachin_native_dyed_attachment" in o]
        assert fixture.image_data(obj, "BaseColor (sRGB, linear A)") == oracle
        if path == off:
            fixture.tidy(obj, materials)
    assert lib.reachin_live_handle_count() == 0 and settings.recipe_json == recipe
    draft.rows[0].mirror_v = True
    blend = OUT / "edited.blend"
    assert bpy.ops.wm.save_as_mainfile(filepath=str(blend)) == {"FINISHED"}
    assert bpy.ops.wm.open_mainfile(filepath=str(blend)) == {"FINISHED"}
    assert bpy.context.scene.reachin_stockings.recipe_json == recipe
    assert bpy.context.scene.reachin_stockings.use_exact_recipe_json
    reopened = bpy.context.scene.reachin_dye
    assert reopened.rows[0].layer_id == copy_id and reopened.rows[0].mirror_v
    obj, = [o for o in bpy.context.scene.objects if "reachin_native_dyed_attachment" in o]
    assert fixture.image_data(obj, "BaseColor (sRGB, linear A)") == expected
    report = {"changed_rgb_pixels": sum(colored[i:i+3] != expected[i:i+3]
              for i in range(0,len(expected),4)), "rgba_sha256": fixture.sha(expected),
              "package": edited_files, "blender": bpy.app.version_string}
    fixture.write(OUT / "report.json", report)
    print("DYE_EDITOR_PASS", report, flush=True)


if __name__ == "__main__":
    assert bpy.app.background and bpy.app.version[:2] == (5, 3)
    main()
