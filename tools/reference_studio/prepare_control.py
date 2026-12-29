"""Prepare a native #102 material-only control using an installed, pinned ReachinStockings add-on."""

import argparse
import hashlib
import json
import sys
from pathlib import Path

import bpy
import numpy as np

from reachin_stockings import abi

CHANGES = {
    "low_oil_no_coat": {"oiliness": 0.0, "coat_weight_override": 0.0},
    "roughness_only": {"specular_roughness_override": 0.55},
}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def sha(path):
    with Path(path).open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def surface(obj):
    mesh = obj.data
    return (
        np.array([v.co[:] for v in mesh.vertices], dtype=np.float32),
        [p.vertices[:] for p in mesh.polygons],
        {layer.name: [u.uv[:] for u in layer.data] for layer in mesh.uv_layers},
    )


def generate(fixt, mode, expected_lib, out):
    check(bpy.app.version[:2] == (5, 3), "requires Blender 5.3")
    data = json.loads(fixt.read_text())
    source = data["sources"]["native"]
    blend = (fixt.parent / source["blend"]).resolve()
    recipe = (fixt.parent / source["recipe"]).resolve()
    check(
        sha(blend) == source["blend_sha256"] and sha(recipe) == source["recipe_sha256"],
        "frozen input mismatch",
    )
    _, loaded, _ = abi.load_library()
    check(sha(loaded) == expected_lib, "native library does not match pinned generator")
    out.mkdir(parents=True, exist_ok=False)
    bpy.ops.wm.open_mainfile(filepath=str(blend), use_scripts=False, load_ui=False)
    scene = bpy.context.scene
    stock = scene.objects[data["garment"]]
    body = scene.objects[data["mannequin"]]
    check(
        len(stock.data.materials) == 1
        and stock.data.shape_keys
        and body.data.shape_keys,
        "unsupported frozen display scene",
    )
    settings = body.reachin_stockings
    settings.generated_object = None
    settings.allow_preview_indentation = False
    for obj in bpy.context.selected_objects:
        obj.select_set(False)
    body.select_set(True)
    bpy.context.view_layer.objects.active = body
    keys = body.data.shape_keys.key_blocks
    saved_pose = {k.name: k.value for k in list(keys)[1:]}
    for n in saved_pose:
        keys[n].value = 0.0
    bpy.context.view_layer.update()
    rec = json.loads(recipe.read_text(encoding="utf-8-sig"))
    rec["textile"].update(CHANGES[mode])
    request = out / "request.rsk.json"
    request.write_text(json.dumps(rec, indent=2))
    scene.reachin_stockings.body_mode = "SELECTED_MESH"
    scene.reachin_stockings.rebuild_material = True
    check(
        "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(request)),
        "recipe rejected",
    )
    scene.reachin_stockings.micro_knit_axis = False
    check("FINISHED" in bpy.ops.reachin.generate_stocking(), "native generation failed")
    generated = settings.generated_object
    check(generated and generated != stock, "source garment unexpectedly replaced")
    a, fa, ua = surface(stock)
    b, fb, ub = surface(generated)
    check(
        np.array_equal(a, b) and fa == fb and ua == ub,
        "neutral vertices, topology or UV no longer match frozen garment",
    )
    mat = generated.data.materials[0]
    check(mat.get("reachin_managed"), "not a managed generator output")
    effective = json.loads(generated.reachin_stockings.recipe_json)
    check(
        effective["textile"] == rec["textile"],
        "effective textile differs from requested isolated control",
    )
    stock.data.materials[0] = mat
    stock.reachin_stockings.recipe_json = generated.reachin_stockings.recipe_json
    bpy.data.objects.remove(generated, do_unlink=True)
    settings.generated_object = stock
    for n, v in saved_pose.items():
        keys[n].value = v
    bpy.context.view_layer.update()
    effective_path = out / "effective.rsk.json"
    effective_path.write_text(json.dumps(effective, indent=2))
    bpy.ops.file.pack_all()
    output = out / "control.blend"
    check(
        "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(output)),
        "packed control save failed",
    )
    source = dict(
        blend=output.name,
        recipe=effective_path.name,
        blend_sha256=sha(output),
        recipe_sha256=sha(effective_path),
        generator=source["generator"],
        generator_library_sha256=expected_lib,
        material=mode,
    )
    (out / "source.json").write_text(json.dumps(source, indent=2) + "\n")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixture", type=Path, required=True)
    p.add_argument("--control", choices=CHANGES, required=True)
    p.add_argument("--native-lib-sha256", required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args(sys.argv[sys.argv.index("--") + 1 :])
    generate(
        args.fixture.resolve(), args.control, args.native_lib_sha256, args.out.resolve()
    )
