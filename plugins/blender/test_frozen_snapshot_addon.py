"""Run with system Python, an installed Blender and matching CLI/FFI binaries."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def prepare(cli, work):
    def run(*args):
        return subprocess.run([cli, *args], cwd=work, check=True, capture_output=True).stdout

    def add(doc, target, *extra):
        (work / "product.json").write_text(json.dumps(doc), encoding="utf-8")
        run("product-library", "add", "--document", "product.json", "--out", target,
            "--source", "synthetic QA", "--license", "unknown", *extra)

    source = ROOT / "validation/asset-v1/black.rsk.json"
    original = json.loads(source.read_bytes())
    (work / "black.json").write_bytes(source.read_bytes())
    doc = json.loads(run("migrate-product", "--recipe", source, "--namespace", "test"))
    add(doc, "one")
    # Keep an independently authored legacy control, never decoded from the snapshot.
    original["textile"]["base_color"] = [0.25, 0.15, 0.5]
    (work / "control.json").write_text(json.dumps(original), encoding="utf-8")
    doc["knit"]["data"]["legacy"]["base_color"] = original["textile"]["base_color"]
    for role in ("instance", "product", "knit"):
        doc[role]["key"]["revision"] = 2
    doc["instance"]["data"]["product"]["revision"] = 2
    doc["product"]["data"]["knit"]["revision"] = 2
    add(doc, "two", "--library", "one")
    run("product-library", "freeze", "--library", "two", "--instance", "test/instance@2",
        "--out", "selected.json")
    # Change only the material asset from the selected color revision, while
    # keeping a separately authored legacy recipe for the same material.
    component = doc["material"]["data"]["legacy"]["industrial"]["components"][1]
    component["linear_density"] = 30.0
    original["industrial"]["components"][1]["linear_density"] = 30.0
    (work / "material-control.json").write_text(json.dumps(original), encoding="utf-8")
    doc["material"]["key"]["revision"] = 2
    doc["product"]["data"]["material"]["revision"] = 2
    doc["product"]["key"]["revision"] = 3
    doc["instance"]["key"]["revision"] = 3
    doc["instance"]["data"]["product"]["revision"] = 3
    add(doc, "three", "--library", "two")
    run("product-library", "freeze", "--library", "three", "--instance", "test/instance@3",
        "--out", "material-selected.json")
    add(json.loads((ROOT / "validation/product-v1/plain-cotton.json").read_bytes()), "cotton")
    return {name: sha((work / name).read_bytes()) for name in
            ("selected.json", "material-selected.json")}


def signature(obj, axis=False):
    mesh = obj.data
    tree = obj.data.materials[0].node_tree
    images = {}
    trees = [tree]
    while trees:
        for node in trees.pop().nodes:
            if node.type == "GROUP":
                trees.append(node.node_tree)
            if node.type == "TEX_IMAGE":
                assert node.image.packed_file and node.label not in images
                images[node.label] = sha(bytes(node.image.packed_file.data))
    assert len(images) == (7 if axis else 6)
    geometry = [[tuple(v.co) for v in mesh.vertices],
                [tuple(p.vertices) for p in mesh.polygons],
                [tuple(d.uv) for d in mesh.uv_layers.active.data],
                [tuple(row) for row in obj.matrix_world]]
    return {"mesh": sha(json.dumps(geometry).encode()), "images": images}


def host(stage, work, cli):
    import bpy

    fixture = json.loads((work / "fixture.json").read_bytes())
    digest = fixture["snapshots"]["selected.json"]
    material_digest = fixture["snapshots"]["material-selected.json"]
    assert bpy.app.version[:2] == (5, 3)
    if stage == "generate":
        assert "FINISHED" in bpy.ops.preferences.addon_install(
            filepath=str(work / "addon.zip"), overwrite=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
    from reachin_stockings import abi
    addon = Path(abi.__file__).resolve().parent
    assert addon.is_relative_to(work)
    if stage == "cold":
        assert not (work / "selected.json").exists()
        assert not (work / "material-selected.json").exists()
        bpy.ops.wm.open_mainfile(filepath=str(work / "result.blend"))
        settings = bpy.context.scene.reachin_stockings
        obj = settings.generated_bundled_object
        saved = json.loads((work / "expected.json").read_bytes())
        assert settings.micro_knit_axis is saved["axis"]
        assert signature(obj, saved["axis"]) == saved["signature"]
        assert obj.reachin_stockings.recipe_json == saved["recipe"]
        assert json.loads(obj["reachin_stockings_meta"])["frozen_product"] == saved["receipt"]
        print("PASS cold reopen", material_digest, saved["signature"]["mesh"], flush=True)
        return

    prefs = bpy.context.preferences.addons["reachin_stockings"].preferences
    prefs.snapshot_cli = str(cli)
    assert not prefs.library_path and not os.environ.get("REACHIN_FFI_LIB")
    expected_library = addon / "lib" / abi.platform_lib_subpath()[0] / abi.platform_lib_subpath()[1]
    member = "reachin_stockings/" + expected_library.relative_to(addon).as_posix()
    with zipfile.ZipFile(work / "addon.zip") as archive:
        assert sha(archive.read(member)) == fixture["library_sha256"]
    calls = []
    load = abi.load_library

    def witnessed_load(preferred_path=""):
        # Observe the library actually returned to the production operator.
        lib, path, info = load(preferred_path)
        assert Path(path).resolve() == expected_library.resolve()
        assert Path(lib._name).resolve() == expected_library.resolve()
        assert Path(info["path"]).resolve() == expected_library.resolve()
        assert sha(Path(path).read_bytes()) == fixture["library_sha256"]
        calls.append({"path": str(Path(path).resolve()), "sha256": fixture["library_sha256"],
                      "abi_version": info["abi_version"], "core_version": info["core_version"]})
        return lib, path, info

    abi.load_library = witnessed_load
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    ops = bpy.ops.reachin

    def legacy(name):
        assert "FINISHED" in ops.load_recipe_json(filepath=str(work / name))
        before = len(calls)
        assert "FINISHED" in ops.generate_stocking()
        assert len(calls) == before + 1
        obj = settings.generated_bundled_object
        assert "frozen_product" not in json.loads(obj["reachin_stockings_meta"])
        return signature(obj, settings.micro_knit_axis)

    def frozen(name, trusted, reference, instance_revision, material_revision):
        old_panel = settings.recipe_json
        old_exact = settings.use_exact_recipe_json
        before = len(calls)
        assert "FINISHED" in ops.generate_snapshot(filepath=str(work / name),
                                                    expected_sha256=trusted)
        assert len(calls) == before + 1
        obj = settings.generated_bundled_object
        assert settings.recipe_json == old_panel and settings.use_exact_recipe_json == old_exact
        assert signature(obj, settings.micro_knit_axis) == reference
        receipt = json.loads(obj["reachin_stockings_meta"])["frozen_product"]
        recipe = obj.reachin_stockings.recipe_json
        assert receipt["snapshot_sha256"] == trusted
        assert receipt["recipe_sha256"] == sha(recipe.encode())
        assert receipt["instance"] == {"id": "test/instance", "revision": instance_revision}
        assert receipt["product"] == {"id": "test/product", "revision": instance_revision}
        assert receipt["material"] == {"id": "test/material", "revision": material_revision}
        assert receipt["provenance"]["license"] == "unknown"
        return obj, receipt, recipe

    assert not settings.micro_knit_axis
    control = legacy("control.json")
    black = legacy("black.json")
    assert control["images"] != black["images"]
    _, receipt1, _ = frozen("selected.json", digest, control, 2, 1)

    material_control = legacy("material-control.json")
    assert material_control["images"] != control["images"]
    assert legacy("black.json") == black
    _, receipt2, recipe2 = frozen("material-selected.json", material_digest, material_control, 3, 2)
    assert receipt1["dependencies"]["material_structure"] != receipt2["dependencies"]["material_structure"]
    assert receipt1["recipe_sha256"] != receipt2["recipe_sha256"]

    # The knit-axis switch is a host-local presentation choice, not an
    # authored ProductLibrary field: old/frozen routes must honor it equally.
    settings.micro_knit_axis = True
    material_axis = legacy("material-control.json")
    black_axis = legacy("black.json")
    assert material_axis["mesh"] == material_control["mesh"]
    assert {k: material_axis["images"][k] for k in material_control["images"]} == material_control["images"]
    axis_only = set(material_axis["images"]) - set(material_control["images"])
    assert len(axis_only) == 1 and "knit" in next(iter(axis_only)).lower()
    obj, receipt, recipe = frozen("material-selected.json", material_digest, material_axis, 3, 2)
    assert receipt == receipt2 and recipe == recipe2

    def state():
        return (settings.recipe_json, settings.use_exact_recipe_json, settings.last_abi_status,
                settings.body_mode, settings.rebuild_material, settings.micro_knit_axis,
                settings.generated_bundled_object.as_pointer(), obj.data.as_pointer(),
                obj["reachin_stockings_meta"], obj.reachin_stockings.recipe_json,
                [[item.as_pointer() for item in group] for group in
                 (bpy.data.objects, bpy.data.meshes, bpy.data.materials, bpy.data.images)])

    rejected = 0

    def refuse(name, expected=None, message="Frozen product rejected"):
        nonlocal rejected
        before = state()
        path = work / name
        try:
            result = ops.generate_snapshot(filepath=str(path),
                                           expected_sha256=expected or sha(path.read_bytes()))
        except RuntimeError as error:
            assert message in str(error), error
        else:
            assert result == {"CANCELLED"}
        assert state() == before
        rejected += 1

    refuse("one", digest)
    refuse("two")
    refuse("cotton")
    snapshot = (work / "selected.json").read_bytes()
    for change in ("wrong_revision", "missing", "unknown", "duplicate"):
        package = json.loads(snapshot)
        assets = package["assets"]
        product = next(a["data"]["product"] for a in assets if "product" in a["data"])
        if change == "wrong_revision":
            product["material"]["revision"] = 9
        elif change == "missing":
            assets.pop()
        elif change == "unknown":
            product["forged_recipe"] = {}
        else:
            assets.append(assets[0])
        (work / "bad").write_bytes(json.dumps(package, indent=2).encode())
        refuse("bad")
    settings.body_mode = "SELECTED_MESH"
    refuse("selected.json")
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.rebuild_material = False
    refuse("selected.json")
    settings.rebuild_material = True
    prefs.snapshot_cli = str(work / "missing-cli" / cli.name)
    refuse("material-selected.json", material_digest)
    prefs.snapshot_cli = str(cli)
    prefs.library_path = str(work / "missing-native-library.so")
    refuse("material-selected.json", material_digest, "ReachinStockings generation failed")
    prefs.library_path = ""
    assert rejected == 11
    assert signature(obj, True) == material_axis
    (work / "expected.json").write_text(json.dumps({
        "signature": material_axis, "receipt": receipt, "recipe": recipe, "axis": True
    }), encoding="utf-8")
    assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(work / "result.blend"))
    assert legacy("black.json") == black_axis
    report = {
        "material_revision_1": receipt1,
        "material_revision_2": receipt2,
        "controls": {"black": black, "color": control, "material": material_control,
                     "material_axis": material_axis, "black_axis": black_axis},
        "material_changed_images": sorted(k for k in control["images"] if
                                          control["images"][k] != material_control["images"][k]),
        "native_loads": calls, "native_zip_member": member, "negative_controls": rejected,
        "axis_image": next(iter(axis_only)),
    }
    (work / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print("PASS installed ZIP, material revisions, axis parity, rejected inputs, old rebuild",
          material_digest, fixture["library_sha256"], flush=True)


def main():
    parser = argparse.ArgumentParser()
    for name in ("blender", "cli", "lib"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--out", type=Path, help="Fresh directory for retained synthetic QA evidence")
    args = parser.parse_args()
    cli = args.cli.resolve()
    lib = args.lib.resolve()

    def run(work):
        digests = prepare(cli, work)
        fixture = {"snapshots": digests, "cli_sha256": sha(cli.read_bytes()),
                   "library_sha256": sha(lib.read_bytes())}
        (work / "fixture.json").write_text(json.dumps(fixture, indent=2), encoding="utf-8")
        inputs = work / "retained-inputs"
        inputs.mkdir()
        for name in ("selected.json", "material-selected.json", "black.json",
                     "control.json", "material-control.json"):
            shutil.copyfile(work / name, inputs / name)
        runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](work / "addon.zip", lib)
        env = dict(os.environ, BLENDER_USER_RESOURCES=str(work / "profile"),
                   BLENDER_USER_SCRIPTS=str(work / "scripts"), BLENDER_USER_CONFIG=str(work / "config"),
                   PYTHONDONTWRITEBYTECODE="1")
        env.pop("REACHIN_FFI_LIB", None)
        for stage in ("generate", "cold"):
            if stage == "cold":
                for name in ("selected.json", "material-selected.json", "product.json", "black.json",
                             "control.json", "material-control.json", "one", "two", "three", "bad", "cotton"):
                    (work / name).unlink()
            subprocess.run([args.blender.resolve(), "-b", "--factory-startup", "-t", "2",
                            "--python-exit-code", "1", "-P", Path(__file__).resolve(), "--",
                            stage, work, cli], check=True, env=env, cwd=work, timeout=300)

    if args.out:
        work = args.out.resolve()
        work.mkdir()
        run(work)
    else:
        with tempfile.TemporaryDirectory(prefix="reachin-frozen-") as folder:
            run(Path(folder).resolve())


if __name__ == "__main__":
    if "--" in sys.argv:
        stage, folder, cli = sys.argv[sys.argv.index("--") + 1:]
        host(stage, Path(folder), Path(cli))
    else:
        main()
