"""Actual CLI recipe -> installed Blender 5.3 native generator -> Cycles replay."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import subprocess
import sys

import bpy
import numpy as np

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
ROUGHNESS = "specular_roughness_override"
WEIGHT = "specular_weight_override"


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def mesh_signature(obj):
    mesh = obj.data
    return (
        [tuple(vertex.co) for vertex in mesh.vertices],
        [tuple(poly.vertices) for poly in mesh.polygons],
        [tuple(loop.uv) for loop in mesh.uv_layers.active.data] if mesh.uv_layers.active else [],
        [tuple(normal.vector) for normal in mesh.corner_normals],
        [tuple(row) for row in obj.matrix_world],
    )


def material_snapshot(obj, *, axis=False):
    material, = [mat for mat in obj.data.materials if mat and mat.get("reachin_managed")]
    bsdf, = [node for node in material.node_tree.nodes if node.type == "BSDF_PRINCIPLED"]
    images = {}
    trees = [material.node_tree]
    while trees:
        for node in trees.pop().nodes:
            if node.type == "GROUP" and node.node_tree:
                trees.append(node.node_tree)
            if node.type == "TEX_IMAGE":
                image = node.image
                assert image is not None and image.packed_file is not None
                assert node.label not in images, node.label
                images[node.label] = (sha(bytes(image.packed_file.data)), image)
    assert len(images) == 6 + axis, sorted(images)
    orm_label, = [label for label in images if label.startswith("ORM")]
    orm = images[orm_label][1]
    assert orm.colorspace_settings.name == "Non-Color"
    pixels = np.empty(len(orm.pixels), dtype=np.float32)
    orm.pixels.foreach_get(pixels)
    roughness_link, = bsdf.inputs["Roughness"].links
    assert roughness_link.from_socket.name == "Green"
    assert roughness_link.from_node.type == "SEPARATE_COLOR"
    orm_link, = roughness_link.from_node.inputs[0].links
    assert orm_link.from_node.image == orm

    preserved = {}
    for name in ("Base Color", "Alpha", "Normal", "Tangent", "Anisotropic",
                 "Anisotropic Rotation", "Coat Weight", "Coat Roughness",
                 "Sheen Weight", "Sheen Roughness", "Transmission Weight"):
        socket = bsdf.inputs[name]
        default = socket.default_value
        if not isinstance(default, (bool, int, float)):
            default = tuple(default)
        preserved[name] = (default, [(link.from_node.type, link.from_socket.name) for link in socket.links])

    return {
        "images": {label: value[0] for label, value in images.items()},
        "orm_label": orm_label,
        "orm": pixels.reshape(-1, 4),
        "roughness": float(bsdf.inputs["Roughness"].default_value),
        "ior_level": float(bsdf.inputs["Specular IOR Level"].default_value),
        "preserved": preserved,
    }


def compare_material(base, candidate, expect_roughness_change):
    assert candidate["preserved"] == base["preserved"]
    label = base["orm_label"]
    assert candidate["orm_label"] == label
    assert {k: v for k, v in base["images"].items() if k != label} == {
        k: v for k, v in candidate["images"].items() if k != label}
    assert np.array_equal(base["orm"][:, [0, 2, 3]], candidate["orm"][:, [0, 2, 3]])
    changed = int(np.count_nonzero(base["orm"][:, 1] != candidate["orm"][:, 1]))
    assert (changed > 0) == expect_roughness_change, changed
    if not expect_roughness_change:
        assert base["images"][label] == candidate["images"][label]
    return changed


def scene_signature(scene, body):
    skin = body.data.materials[0].node_tree.nodes.get("Principled BSDF")
    return (
        mesh_signature(body),
        tuple(skin.inputs["Base Color"].default_value),
        float(skin.inputs["Roughness"].default_value),
        tuple(tuple(row) for row in scene.camera.matrix_world),
        float(scene.camera.data.lens),
        sorted((ob.name, tuple(tuple(row) for row in ob.matrix_world),
                float(ob.data.energy), float(ob.data.size), float(ob.data.size_y),
                tuple(ob.data.color))
               for ob in scene.objects if ob.type == "LIGHT"),
        scene.render.engine, scene.cycles.device, scene.cycles.samples,
        scene.cycles.seed, scene.render.resolution_x, scene.render.resolution_y,
        scene.view_settings.exposure,
    )


def render(scene, path):
    scene.render.filepath = str(path)
    assert "FINISHED" in bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(str(path), check_existing=False)
    try:
        assert image.is_float and image.colorspace_settings.interop_id == "lin_rec709_scene"
        data = np.empty(len(image.pixels), dtype=np.float32)
        image.pixels.foreach_get(data)
        assert np.all(np.isfinite(data))
        return data.reshape(-1, 4)[:, :3].copy()
    finally:
        bpy.data.images.remove(image)


def delta(a, b):
    diff = np.abs(a - b)
    return {"mean_abs_rgb": float(diff.mean()), "max_abs_rgb": float(diff.max()),
            "changed_pixels": int(np.count_nonzero(diff.max(axis=1) > 1e-6))}


def edit_highlight(**params):
    assert "FINISHED" in bpy.ops.reachin.edit_highlight_controls(**params)


def check_editor_validation(settings, authored):
    from reachin_stockings.highlight_controls import FIELDS, edit_highlight_recipe

    # An unknown nested number and its escaped key must not be decoded and rewritten.
    private = r'"\u006Fther": {"metric": 0.1000000000000000000000001, "s": "}, {"}'
    seed = json.dumps(authored)
    seed = seed.replace('"textile": {', '"textile": {' + private + ', "specular_weight_override": null, ', 1)
    settings.recipe_json = seed
    settings.use_exact_recipe_json = True
    fields = [key.removesuffix("_override") for key in sorted(FIELDS)]
    assert len(fields) == 7
    edit_highlight()
    assert settings.recipe_json == seed and settings.use_exact_recipe_json
    edit_highlight(specular_weight_mode="SET", specular_weight=0.0)
    assert json.loads(settings.recipe_json)["textile"][WEIGHT] == 0
    assert private in settings.recipe_json and settings.use_exact_recipe_json
    edit_highlight(specular_weight_mode="AUTO")
    assert WEIGHT not in json.loads(settings.recipe_json)["textile"]
    assert private in settings.recipe_json and settings.use_exact_recipe_json

    def refused(**params):
        state = (settings.recipe_json, settings.use_exact_recipe_json)
        try:
            result = bpy.ops.reachin.edit_highlight_controls(**params)
        except RuntimeError:
            pass  # Blender exposes ERROR reports to scripted operator callers.
        else:
            assert result == {"CANCELLED"}, params
        assert (settings.recipe_json, settings.use_exact_recipe_json) == state

    refused(specular_weight_mode="SET", specular_weight=-0.25)
    refused(specular_weight_mode="SET", specular_weight=1.25)
    refused(specular_weight_mode="SET", specular_weight=float("nan"))
    refused(specular_weight_mode="AUTO", expected_recipe="not-the-open-recipe")
    settings.recipe_json = seed.replace('"textile": {', '"textile": {"oiliness": 0, ', 1)
    refused(specular_weight_mode="SET", specular_weight=0.25)
    settings.recipe_json = '{"textile":{},"garment_class":"stocking",' + seed.lstrip()[1:]
    refused(specular_weight_mode="SET", specular_weight=0.25)
    for field in fields:
        key = field + "_override"
        assert edit_highlight_recipe(seed, {}) == seed
        edited = edit_highlight_recipe(seed, {key: 0.0})
        assert json.loads(edited)["textile"][key] == 0.0 and private in edited
        assert key not in json.loads(edit_highlight_recipe(edited, {key: None}))["textile"]
    return fields


def check_native_fiber_editor(scene, body, source, baseline, frozen_geometry):
    settings = scene.reachin_stockings
    bpy.context.view_layer.objects.active = body
    assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(source))
    before = json.loads(settings.recipe_json)
    settings.micro_knit_axis = True
    choices = {
        "coat_roughness": 0.68, "anisotropy": 0.76, "axis_rotation": 0.0,
        "micro_normal": 0.0, "roughness_variation": 0.0,
    }
    kwargs = {f"{k}_mode": "SET" for k in choices}
    edit_highlight(**kwargs, **choices)
    raw_recipe = json.loads(settings.recipe_json)
    for key, value in choices.items():
        assert math.isclose(raw_recipe["textile"].pop(key + "_override"), value, abs_tol=1e-6)
    assert raw_recipe == before

    def generate():
        bpy.context.view_layer.objects.active = body
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        stock = body.reachin_stockings.generated_object
        assert mesh_signature(stock) == frozen_geometry
        return material_snapshot(stock, axis=True)

    first = generate()
    axis_label, = [label for label in first["images"] if label.startswith("Knit axis")]
    micro_label, = [label for label in first["images"] if label.startswith("MicroDetail_Normal")]
    norm_label, = [label for label in first["images"] if label == "Normal (Non-Color)"]
    assert len(first["preserved"]["Tangent"][1]) == 1
    assert len(first["preserved"]["Anisotropic"][1]) == 1
    assert math.isclose(first["preserved"]["Anisotropic"][0], .76, abs_tol=1e-6)
    assert math.isclose(first["preserved"]["Coat Roughness"][0], .68, abs_tol=1e-6)
    assert first["preserved"]["Coat Weight"] == baseline["preserved"]["Coat Weight"]
    assert first["images"][norm_label] == baseline["images"][norm_label]
    assert first["images"][micro_label] != baseline["images"][micro_label]
    for label, sha in baseline["images"].items():
        if label not in {micro_label, baseline["orm_label"]}:
            assert first["images"][label] == sha
    assert np.unique(first["orm"][:, 1]).size == 1
    assert np.array_equal(first["orm"][:, [0, 2, 3]], baseline["orm"][:, [0, 2, 3]])

    edit_highlight(axis_rotation_mode="SET", axis_rotation=.5)
    turned = generate()
    assert turned["images"][axis_label] != first["images"][axis_label]
    assert {k: v for k, v in turned["images"].items() if k != axis_label} == {
        k: v for k, v in first["images"].items() if k != axis_label
    }
    assert turned["preserved"] == first["preserved"]
    settings.micro_knit_axis = False
    edit_highlight(**{f"{key}_mode": "AUTO" for key in choices})
    assert json.loads(settings.recipe_json) == before
    bpy.context.view_layer.objects.active = body
    assert "FINISHED" in bpy.ops.reachin.generate_stocking()
    reset = material_snapshot(body.reachin_stockings.generated_object)
    assert reset["images"] == baseline["images"]
    assert reset["preserved"] == baseline["preserved"]
    return {"changed_micro_and_independent_axis": True, "uniform_roughness": True, "auto_restored": True}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    out = args.out.resolve()
    out.mkdir()  # no accidental repeat into old evidence
    cli, lib_path = args.cli.resolve(), args.lib.resolve()
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash.decode() == "02f0899d78e3"

    source = out / "source.rsk.json"
    authored = json.loads((REPO / "validation/asset-v1/black.rsk.json").read_text(encoding="utf-8"))
    assert ROUGHNESS not in authored["textile"] and WEIGHT not in authored["textile"]
    authored["export"]["macro_resolution"] = 256
    authored["export"]["micro_resolution"] = 64
    source.write_text(json.dumps(authored), encoding="utf-8")

    def apply(name, original, *options):
        path = out / (name + ".rsk.json")
        subprocess.run([str(cli), "material-look", "apply", "--recipe", str(original),
                        "--out", str(path), *options], check=True)
        return path

    rough = apply("roughness", source, "--profile", "soft-highlight-v1", "--specular-weight", "auto")
    soft = apply("soft", source, "--profile", "soft-highlight-v1")
    muted = apply("muted", source, "--profile", "muted-highlight-v1")
    reset = apply("reset", soft, "--specular-roughness", "auto", "--specular-weight", "auto")
    paths = {"baseline": source, "roughness": rough, "soft": soft, "muted": muted, "reset": reset}
    controls = {"baseline": (None, None), "roughness": (.50, None),
                "soft": (.50, .65), "muted": (.53, .36), "reset": (None, None)}
    for name, path in paths.items():
        recipe = json.loads(path.read_text(encoding="utf-8"))
        for key, expected in zip((ROUGHNESS, WEIGHT), controls[name]):
            if expected is None:
                assert key not in recipe["textile"]
            else:
                assert recipe["textile"].pop(key) == expected
        assert recipe == authored, name

    os.environ.pop("REACHIN_FFI_LIB", None)
    builder = runpy.run_path(str(HERE / "build_zip.py"))
    addon = builder["build_zip"](out / "addon.zip", lib_path)
    assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(addon), overwrite=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
    bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""
    from reachin_stockings import abi

    _, used, _ = abi.load_library()
    packaged = Path(abi.__file__).resolve().parent / "lib" / Path(*abi.platform_lib_subpath())
    assert used.resolve() == packaged.resolve()
    assert sha(used.read_bytes()) == sha(lib_path.read_bytes())

    # The actual selected mannequin, native stocking and unmodified external
    # body/lights make an end-to-end rendering gate, not a shader coupon.
    helper = runpy.run_path(str(HERE / "render_cycles_optics.py"))
    scene = bpy.context.scene
    helper["setup_cycles"](scene, 144, 208, samples=12, raw=True)
    scene.cycles.seed = 0
    scene.render.threads_mode = "FIXED"
    scene.render.threads = 2
    scene.camera = helper["make_camera"]("Camera", (.28, -1.65, .50), (0., 0., .4), 55.)
    helper["make_strip_light"]("Key", (-.9, -1.1, .75), (0., 0., .45), 140.)
    helper["make_strip_light"]("Fill", (1.1, -.7, .70), (0., 0., .45), 95.)
    body = helper["load_obj_z_up"](helper["BUNDLED_OBJ"], "Selected CC0 mannequin")
    skin = bpy.data.materials.new("User skin")
    skin.node_tree.nodes.get("Principled BSDF").inputs["Base Color"].default_value = (.76, .54, .42, 1.)
    skin.node_tree.nodes.get("Principled BSDF").inputs["Roughness"].default_value = .58
    body.data.materials.append(skin)
    body.reachin_stockings.allow_preview_indentation = False
    body.select_set(True)
    bpy.context.view_layer.objects.active = body
    bpy.context.view_layer.update()
    body_name = body.name
    static_scene = scene_signature(scene, body)
    settings = scene.reachin_stockings
    settings.body_mode = "SELECTED_MESH"
    settings.rebuild_material = True
    settings.micro_knit_axis = False

    snapshots, images, report = {}, {}, {}
    report["editor_fields"] = check_editor_validation(settings, authored)
    paths["ui_muted"] = source
    controls["ui_muted"] = (.53, .36)
    frozen_geometry = None
    packed_candidates = {name: out / (name + ".blend") for name in ("soft", "ui_muted")}
    stock_name = None
    for name, path in paths.items():
        bpy.context.view_layer.objects.active = body
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(path))
        assert settings.use_exact_recipe_json
        if name == "ui_muted":
            existing = body.reachin_stockings.generated_object
            existing_graph = material_snapshot(existing)
            edit_highlight(specular_roughness_mode="SET", specular_roughness=.53,
                           specular_weight_mode="SET", specular_weight=.36)
            assert settings.use_exact_recipe_json
            assert existing == body.reachin_stockings.generated_object
            current_graph = material_snapshot(existing)
            assert compare_material(existing_graph, current_graph, False) == 0
            assert current_graph["ior_level"] == existing_graph["ior_level"]
            assert current_graph["roughness"] == existing_graph["roughness"]
            requested = json.loads(settings.recipe_json)
            for key, target in zip((ROUGHNESS, WEIGHT), controls[name]):
                assert math.isclose(requested["textile"].pop(key), target, abs_tol=1e-6)
            assert requested == authored
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        stock = body.reachin_stockings.generated_object
        assert stock is not None and stock.type == "MESH"
        actual = json.loads(stock.reachin_stockings.recipe_json)
        for key, expected in zip((ROUGHNESS, WEIGHT), controls[name]):
            v = actual["textile"].get(key)
            if name == "ui_muted":
                assert math.isclose(v, expected, abs_tol=1e-6)
            else:
                assert v == expected
        bpy.context.view_layer.update()
        assert scene_signature(scene, body) == static_scene
        shape = mesh_signature(stock)
        if frozen_geometry is None:
            frozen_geometry = shape
            stock_name = stock.name
        else:
            assert shape == frozen_geometry
        assert shape[0] and shape[1] and shape[2], "generated native stocking must have geometry and UVs"
        snapshot = material_snapshot(stock)
        snapshots[name] = snapshot
        roughness, weight = controls[name]
        if roughness is not None:
            assert math.isclose(snapshot["roughness"], roughness, abs_tol=1e-6)
        if weight is not None:
            assert math.isclose(snapshot["ior_level"], weight * .5, abs_tol=1e-6)
        changed = compare_material(snapshots["baseline"], snapshot, name in ("roughness", "soft", "muted", "ui_muted"))
        if name == "soft":
            # Same roughness and texture bytes, only the main specular weight changes.
            assert compare_material(snapshots["roughness"], snapshot, False) == 0
            assert snapshot["roughness"] == snapshots["roughness"]["roughness"]
            assert snapshot["ior_level"] != snapshots["roughness"]["ior_level"]
        if name in packed_candidates:
            assert "FINISHED" in bpy.ops.file.pack_all()
            assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(packed_candidates[name]))
        images[name] = render(scene, out / (name + ".exr"))
        difference = delta(images["baseline"], images[name])
        report[name] = {"roughness": snapshot["roughness"], "ior_level": snapshot["ior_level"],
                        "changed_orm_green_texels": changed, "linear_vs_baseline": difference}
        marker = "MATERIAL_LOOK_EDITOR_READBACK" if name == "ui_muted" else "MATERIAL_LOOK_READBACK"
        print(marker + " " + json.dumps({"lane": name, **report[name]}), flush=True)

    assert delta(images["baseline"], images["reset"])["max_abs_rgb"] <= 1e-6
    assert snapshots["baseline"]["images"] == snapshots["reset"]["images"]
    for a, b in (("baseline", "roughness"), ("roughness", "soft"), ("baseline", "muted")):
        comparison = delta(images[a], images[b])
        assert comparison["changed_pixels"] > 100 and comparison["mean_abs_rgb"] > 1e-6, (a, b, comparison)
        report[a + "_to_" + b] = comparison

    assert snapshots["ui_muted"]["images"] == snapshots["muted"]["images"]
    assert snapshots["ui_muted"]["preserved"] == snapshots["muted"]["preserved"]
    assert snapshots["ui_muted"]["ior_level"] == snapshots["muted"]["ior_level"]
    assert snapshots["ui_muted"]["roughness"] == snapshots["muted"]["roughness"]
    report["editor_cli_parity"] = delta(images["ui_muted"], images["muted"])
    assert report["editor_cli_parity"]["max_abs_rgb"] <= 1e-6
    report["fiber_editor"] = check_native_fiber_editor(scene, body, source, snapshots["baseline"], frozen_geometry)

    # Reopen packed native output after removing now-embedded input recipes and
    # disabling the addon. Rendering consumes the saved mesh and packed textures.
    for path in set(paths.values()):
        path.unlink()
    assert "FINISHED" in bpy.ops.preferences.addon_disable(module="reachin_stockings")
    for name, packed in packed_candidates.items():
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(packed), load_ui=False, use_scripts=False)
        reopened = bpy.data.objects[stock_name]
        assert mesh_signature(reopened) == frozen_geometry
        reopened_snapshot = material_snapshot(reopened)
        assert compare_material(snapshots[name], reopened_snapshot, False) == 0
        assert reopened_snapshot["ior_level"] == snapshots[name]["ior_level"]
        assert reopened_snapshot["roughness"] == snapshots[name]["roughness"]
        reopened_scene = bpy.context.scene
        assert scene_signature(reopened_scene, bpy.data.objects[body_name]) == static_scene
        reproduced = render(reopened_scene, out / (name + "-reopened.exr"))
        key = "reopen" if name == "soft" else "editor_reopen"
        report[key] = delta(images[name], reproduced)
        assert report[key]["max_abs_rgb"] <= 1e-6, report[key]
    (out / "receipt.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print("BLENDER53_MATERIAL_LOOK_PASS " + json.dumps(report), flush=True)


if __name__ == "__main__":
    main()
