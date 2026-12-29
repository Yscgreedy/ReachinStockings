"""Actual installed ZIP, FFI, native pose and Cycles regression; disposable Blender only."""

import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import sys
from unittest.mock import patch

import bpy
from mathutils import Vector

HERE = Path(__file__).resolve().parent
PATH_BEFORE_FIXTURE = list(sys.path)
sys.path.insert(0, str(HERE))
try:
    from test_native_stockings import host, oracle, reference
finally:
    # The addon under test must resolve only from Blender's installed ZIP.
    sys.path[:] = PATH_BEFORE_FIXTURE

ROOT = HERE.parents[1]
BRIDGE, OUT, LIB = map(Path, sys.argv[sys.argv.index("--") + 1 :])


def inventory():
    return tuple(tuple(sorted(c.keys())) for c in (
        bpy.data.meshes, bpy.data.objects, bpy.data.armatures, bpy.data.shape_keys,
        bpy.data.materials, bpy.data.images, bpy.data.node_groups, bpy.data.collections,
    ))


def source_snapshot(body, arm):
    return (
        tuple(map(tuple, body.matrix_world)), tuple(map(tuple, arm.matrix_world)),
        tuple(tuple(v.co) for v in body.data.vertices),
        tuple(tuple(p.vertices) for p in body.data.polygons),
        tuple(tuple((g.group, g.weight) for g in v.groups) for v in body.data.vertices),
        tuple((k.name, k.value, tuple(tuple(v.co) for v in k.data))
              for k in body.data.shape_keys.key_blocks),
        tuple((b.name, b.parent.name if b.parent else None, tuple(map(tuple, b.matrix_local)), dict(b.items()))
              for b in arm.data.bones),
        tuple((b.name, tuple(map(tuple, b.matrix))) for b in arm.pose.bones),
        tuple((m.name, m.type, m.object, m.use_deform_preserve_volume) for m in body.modifiers),
        tuple(bpy.context.selected_objects), bpy.context.view_layer.objects.active,
    )


def operation(path, side):
    return bpy.ops.reachin.attach_native_stocking(filepath=str(path), side=side)


def refuse(path, side, contains, pair):
    before, source = inventory(), source_snapshot(*pair[:2])
    try:
        result = operation(path, side)
    except RuntimeError as exc:
        assert contains in str(exc), (contains, str(exc))
    else:
        assert result == {"CANCELLED"}, result
    assert inventory() == before, contains
    assert source_snapshot(*pair[:2]) == source, contains
    print("ATTACH_REJECT", contains, flush=True)


def configure_render(body):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 20
    scene.cycles.seed = 37
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_denoising = False
    scene.render.resolution_x, scene.render.resolution_y = 120, 152
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.view_settings.view_transform = "Standard"
    scene.render.film_transparent = False
    scene.world = bpy.data.worlds.new("Controlled world")
    scene.world.use_nodes = True
    bg = scene.world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.16, 0.16, 0.16, 1.0)
    bg.inputs["Strength"].default_value = 0.45

    def aim(obj, location, target):
        bpy.context.collection.objects.link(obj)
        obj.location = location
        obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()

    camera = bpy.data.cameras.new("Locked camera")
    camera.type, camera.ortho_scale = "ORTHO", 1.10
    scene.camera = bpy.data.objects.new(camera.name, camera)
    aim(scene.camera, (0.34, -1.9, 0.55), (0.0, 0.0, 0.50))
    for name, pos, energy, size in (
        ("Key", (-0.7, -1.0, 0.9), 90.0, 0.65),
        ("Fill", (0.7, -0.5, 0.8), 42.0, 0.9),
    ):
        light = bpy.data.lights.new(name, "AREA")
        light.energy, light.shape, light.size = energy, "DISK", size
        aim(bpy.data.objects.new(name, light), pos, (0.0, 0.0, 0.45))
    # The untouched original body is present in all renders; compare only the
    # output's Armature at the same authored source pose and driven shape value.
    assert not body.hide_render


def render(label):
    scene = bpy.context.scene
    scene.render.filepath = str(OUT / f"{label}.exr")
    bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(scene.render.filepath, check_existing=False)
    try:
        pixels = tuple(image.pixels)
        assert len(pixels) == 4 * 120 * 152 and all(map(math.isfinite, pixels))
        return pixels
    finally:
        bpy.data.images.remove(image)


def compare(pair, authored, rig, split, objects, label):
    bpy.context.view_layer.update()
    probe, _observed = authored.sample(bpy.context, *pair, previous=rig)
    predictions = {p["side"]: p for p in oracle(str(BRIDGE), probe) if p["lod"] == 0}
    graph = bpy.context.evaluated_depsgraph_get()
    coords = {}
    for side, obj in objects.items():
        prediction = predictions[side]
        meta = json.loads(obj[authored.ATTACHMENT_PROP])
        assert obj[authored.SOURCE_PROP] == pair[0] and meta["side"] == side
        assert meta["source_rig_sha256"] == prediction["source_rig_sha256"]
        assert meta["shape_order"] == "relative_shape_keys_then_linear_armature"
        assert len(obj.modifiers) == 1 and obj.modifiers[0].object == pair[1]
        assert len(obj.data.uv_layers) == 1 and obj.data.has_custom_normals
        material, = obj.data.materials
        assert material.get("reachin_managed") and material.use_nodes
        images = [node.image for node in material.node_tree.nodes if node.type == "TEX_IMAGE"]
        assert len(images) >= 4 and all(im.packed_file is not None for im in images)
        expected, actual = [], []
        norm = 0
        moved = 0
        mapped = split[side]
        # Independently check every loop's tangent-split parent, not nearest
        # point matching; compare generated weights to the old Rust oracle.
        assert [mapped[l.vertex_index] for l in obj.data.loops] == prediction["indices"]
        for vertex, raw in zip(obj.data.vertices, mapped, strict=True):
            assert math.dist(tuple(vertex.co), host(prediction["positions"][raw])) <= 1e-7
            row = prediction["vertices"][raw]
            want = {w["joint_id"]: w["weight"] for w in row["influences"]}
            got = {pair[1].data.bones[obj.vertex_groups[g.group].name]["rs_id"]: g.weight
                   for g in vertex.groups}
            assert len(want) == 8 and got.keys() == want.keys()
            assert all(abs(want[k] - got[k]) <= 1e-6 for k in got)
            norm = max(norm, abs(sum(got.values()) - 1))
        evaluated = obj.evaluated_get(graph)
        for v, i in zip(evaluated.data.vertices, mapped, strict=True):
            world = tuple(evaluated.matrix_world @ v.co)
            target = host(prediction["posed"][i])
            if math.dist(world, host(prediction["positions"][i])) > 1e-4:
                moved += 1
            actual.append(world)
            expected.append(target)
        error = max(math.dist(a, b) for a, b in zip(expected, actual, strict=True))
        assert error <= 1e-5 and norm <= 1e-6, (error, norm)
        coords[side] = actual
        print("ATTACH_READBACK", json.dumps({
            "case": label, "side": side, "vertices": len(actual), "moved": moved,
            "weight_norm_max": norm, "position_error_m": error,
        }, allow_nan=False), flush=True)
    return coords


def generated(authored):
    return {o["reachin_attachment_side"]: o for o in bpy.context.scene.objects
            if authored.ATTACHMENT_PROP in o}


def run():
    pair, names = reference()
    body, arm, semantic, manifest = pair
    OUT.mkdir(parents=True, exist_ok=False)
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, native_attachment as authored
    addon_path = Path(authored.__file__).resolve().parent
    assert addon_path.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    assert (addon_path / "native_source.py").read_bytes() == (HERE / "native_source.py").read_bytes()
    lib, loaded_path, _info = abi.load_library()
    assert loaded_path.is_relative_to(addon_path)
    assert hashlib.sha256(loaded_path.read_bytes()).digest() == hashlib.sha256(LIB.read_bytes()).digest()

    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee", s_end=0.62, open_toe=True, thigh_squish=0.0)
    recipe["export"]["fit_basis"] = "target_neutral"
    recipe_path = OUT / "neutral.rsk.json"
    recipe_path.write_text(json.dumps(recipe, allow_nan=False))
    assert bpy.ops.reachin.load_recipe_json(filepath=str(recipe_path)) == {"FINISHED"}
    settings = bpy.context.scene.reachin_stockings
    before = lib.reachin_live_handle_count()
    with abi.generate_static_assets(lib, (ROOT / "validation/asset-v1/black.rsk.json").read_text()) as legacy:
        assert legacy.lod0_mesh()["triangle_count"] == 5306
        try:
            legacy.native_attachment_receipt()
        except abi.ReachinAbiError as exc:
            assert exc.status == abi.REACHIN_STATUS_NOT_AVAILABLE
        else:
            raise AssertionError("legacy static asset unexpectedly provided a native receipt")
    assert lib.reachin_live_handle_count() == before
    declaration = OUT / "binding.json"
    document = dict(schema=authored.MANIFEST_SCHEMA, semantic=semantic, rig=manifest)
    declaration.write_text(json.dumps(document, allow_nan=False))
    body.select_set(True)
    arm.select_set(False)
    assert not bpy.ops.reachin.attach_native_stocking.poll()
    arm.select_set(True)
    assert bpy.ops.reachin.attach_native_stocking.poll()
    refuse(declaration, "UNSET", "select Left or Right", pair)
    exact_recipe = settings.recipe_json
    closed = dict(recipe, silhouette=dict(recipe["silhouette"], open_toe=False))
    settings.recipe_json = json.dumps(closed, allow_nan=False)
    refuse(declaration, "LEFT", "requires a Standard neutral open-toe recipe", pair)
    settings.recipe_json = exact_recipe
    altered = OUT / "altered.json"
    altered.write_text(json.dumps(dict(document, rig=dict(manifest, rig_revision=8))))
    refuse(altered, "LEFT", "revision mismatch", pair)
    altered.write_text(json.dumps(dict(document, rig=dict(manifest, topology_sha256="0"*64))))
    refuse(altered, "LEFT", "topology mismatch", pair)
    altered.write_text(declaration.read_text().replace('"schema":', '"schema": "duplicate", "schema":', 1))
    refuse(altered, "LEFT", "duplicate manifest field", pair)
    body.location.z += 0.001
    bpy.context.view_layer.update()
    refuse(declaration, "LEFT", "exact neutral Standard reference", pair)
    body.location.z = 0.0
    bpy.context.view_layer.update()
    body.data.shape_keys.key_blocks["pulse"].value = 0.5
    bpy.context.view_layer.update()
    refuse(declaration, "LEFT", "unsupported or active shape", pair)
    body.data.shape_keys.key_blocks["pulse"].value = 0.0
    bpy.context.view_layer.update()
    original = source_snapshot(body, arm)

    def late_failure(*args, **kwargs):
        original_builder(*args, **kwargs)
        raise ValueError("synthetic late material transaction fault")

    original_builder = authored.materials.on_stocking_generated
    with patch.object(authored.materials, "on_stocking_generated", side_effect=late_failure):
        refuse(declaration, "LEFT", "late material transaction fault", pair)
    probe, _observed = authored.sample(bpy.context, *pair)
    rig = probe["rig"]
    probe["version"] = 1
    split = {}
    for side in ("left", "right"):
        before = lib.reachin_live_handle_count()
        with abi.generate_native_attachment(lib, settings.recipe_json, probe, side) as handle:
            receipt = handle.native_attachment_receipt()
            split[side] = [r["provenance"]["raw_vertex"] for r in receipt["binding"]["vertices"]]
            assert receipt["binding"]["bound_count"] == len(split[side])
            assert handle.info()["lod_count"] == 1
        assert lib.reachin_live_handle_count() == before
        assert operation(declaration, side.upper()) == {"FINISHED"}
        assert source_snapshot(body, arm) == original
        assert lib.reachin_live_handle_count() == before
    objects = generated(authored)
    assert set(objects) == {"left", "right"} and len(bpy.data.armatures) == 1
    refuse(declaration, "LEFT", "already exists", pair)
    neutral = compare(pair, authored, rig, split, objects, "neutral")
    arm.pose.bones[names[4]].rotation_mode = "XYZ"
    arm.pose.bones[names[4]].rotation_euler.x = 0.48
    left = compare(pair, authored, rig, split, objects, "left_flex")
    assert left["left"] != neutral["left"] and left["right"] == neutral["right"]
    arm.pose.bones[names[15]].rotation_mode = "XYZ"
    arm.pose.bones[names[15]].rotation_euler.x = -0.29
    bilateral = compare(pair, authored, rig, split, objects, "bilateral_flex")
    assert bilateral["left"] == left["left"] and bilateral["right"] != left["right"]
    body.data.shape_keys.key_blocks["pulse"].value = 0.65
    combined = compare(pair, authored, rig, split, objects, "combined")
    assert all(combined[s] != bilateral[s] for s in objects)

    configure_render(body)
    a = render("attached")
    for obj in objects.values():
        obj.modifiers[0].show_render = False
    static = render("shape_only_control")
    for obj in objects.values():
        obj.modifiers[0].show_render = True
    path = str(OUT / "installed_native_attachment.blend")
    bpy.ops.wm.save_as_mainfile(filepath=path)
    declaration.unlink()
    recipe_path.unlink()
    bpy.ops.wm.open_mainfile(filepath=path)
    pair = bpy.data.objects["Surface"], bpy.data.objects["Control"], semantic, manifest
    objects = generated(authored)
    assert compare(pair, authored, rig, split, objects, "reopened") == combined
    b = render("reopened")
    repeat = max(abs(x-y) for x, y in zip(a, b, strict=True))
    visible = [max(abs(a[i+j]-static[i+j]) for j in range(3)) for i in range(0, len(a), 4)]
    changed = sum(x > 0.005 for x in visible)
    assert repeat <= 1e-6 and changed >= 30 and max(visible) > 0.025, (repeat, changed, max(visible))
    for index in (4, 15):
        pair[1].pose.bones[names[index]].rotation_euler.x = 0
    shape = pair[0].data.shape_keys.key_blocks["pulse"]
    shape_only = compare(pair, authored, rig, split, objects, "shape_only")
    assert all(shape_only[s] != neutral[s] for s in objects)
    shape.value = 0
    assert compare(pair, authored, rig, split, objects, "return") == neutral
    print("BLENDER53_INSTALLED_NATIVE_ATTACHMENT_PASS", json.dumps({
        "readbacks": 14, "negatives": 9, "cycles_changed_pixels": changed,
        "tangent_duplicate_vertices": {s: len(m) - len(set(m)) for s, m in split.items()},
        "max_linear_rgb_delta": max(visible), "packed_reopen_rgb_max_delta": repeat,
    }, allow_nan=False), flush=True)


if __name__ == "__main__":
    assert __debug__ and bpy.app.background and not bpy.data.filepath
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    run()
