"""Real installed ZIP + multi-item ABI + Cycles acceptance on Blender 5.3."""

from __future__ import annotations

import copy
import ctypes
import hashlib
import json
import math
import runpy
import struct
import sys
from pathlib import Path
from unittest.mock import patch

import bpy
from mathutils import Vector

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT, LIB = (Path(a).resolve() for a in sys.argv[sys.argv.index("--") + 1:])
SIZE = (144, 168)


def inventory():
    return tuple(tuple(sorted(c.keys())) for c in (
        bpy.data.meshes, bpy.data.objects, bpy.data.materials, bpy.data.images,
        bpy.data.node_groups, bpy.data.collections,
    ))


def crc_indices(mesh):
    indices = [idx for p in mesh.polygons for idx in p.vertices]
    return hashlib.sha256(struct.pack(f"<{len(indices)}I", *indices)).hexdigest()


def f32(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


def exact_body(mesh):
    points, triangles = [], []
    path = ROOT / "crates/reachin-body/assets/mannequins/cc0_female_lower.obj"
    for line in path.read_text().splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "v":
            x, y, z = map(lambda v: f32(float(v)), fields[1:4])
            points.append((x, -z, y))
        if fields[0] == "f":
            face = [int(token) - 1 for token in fields[1:]]
            triangles.extend((face[0], u, v) for u, v in zip(face[1:], face[2:]))
    assert len(points) == 3900 and len(triangles) == 7796
    assert [tuple(v.co) for v in mesh.vertices] == points
    assert [tuple(p.vertices) for p in mesh.polygons] == triangles
    assert mesh.has_custom_normals


def operation(path):
    return bpy.ops.reachin.generate_independent_bilateral(filepath=str(path))


def count_handles(lib):
    lib.reachin_live_multi_item_handle_count.argtypes = []
    lib.reachin_live_multi_item_handle_count.restype = ctypes.c_size_t
    return lib.reachin_live_handle_count(), lib.reachin_live_multi_item_handle_count()


def scene_state(lib, original):
    settings = bpy.context.scene.reachin_stockings
    return (
        inventory(), count_handles(lib), tuple(bpy.context.selected_objects),
        bpy.context.view_layer.objects.active, settings.recipe_json,
        settings.generated_bundled_object, tuple(original.location),
        dict(original.items()), crc_indices(original.data),
    )


def refuse(path, contains, lib, original):
    before = scene_state(lib, original)
    try:
        result = operation(path)
    except RuntimeError as exc:
        assert contains in str(exc), (contains, str(exc))
    else:
        assert result == {"CANCELLED"}, result
    assert before == scene_state(lib, original), contains
    print("BILATERAL_REJECT", contains, flush=True)


def configure_render():
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 32
    scene.cycles.seed = 37
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_denoising = False
    scene.render.resolution_x, scene.render.resolution_y = SIZE
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.view_settings.view_transform = "Standard"
    scene.render.film_transparent = False
    scene.world = bpy.data.worlds.new("Controlled bilateral world")
    scene.world.use_nodes = True
    bg = scene.world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.12, 0.12, 0.12, 1.0)
    bg.inputs["Strength"].default_value = 0.35

    def aim(obj, location, target):
        bpy.context.collection.objects.link(obj)
        obj.location = location
        obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()

    camera = bpy.data.cameras.new("Locked bilateral camera")
    camera.type = "ORTHO"
    scene.camera = bpy.data.objects.new(camera.name, camera)
    aim(scene.camera, (0, -2.0, 0.54), (0.0, 0.0, 0.50))
    for name, pos, energy, size in (
        ("Bilateral Key", (-0.6, -1.0, 0.9), 105, 0.68),
        ("Bilateral Fill", (0.7, -0.7, 0.8), 68, 0.9),
    ):
        light = bpy.data.lights.new(name, "AREA")
        light.energy, light.shape, light.size = energy, "DISK", size
        aim(bpy.data.objects.new(name, light), pos, (0, 0, 0.43))


def render(label):
    scene = bpy.context.scene
    scene.render.filepath = str(OUT / (label + ".exr"))
    bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(scene.render.filepath, check_existing=False)
    try:
        data = tuple(image.pixels)
        assert len(data) == 4 * math.prod(SIZE) and all(map(math.isfinite, data))
        return data
    finally:
        bpy.data.images.remove(image)


def compare(first, second, side):
    x0, x1 = (SIZE[0] // 2, SIZE[0]) if side == "left" else (0, SIZE[0] // 2)
    return sum(
        max(abs(first[(y * SIZE[0] + x) * 4 + c] - second[(y * SIZE[0] + x) * 4 + c])
            for c in range(3)) > 0.007
        for y in range(SIZE[1]) for x in range(x0, x1)
    )


def mesh_evidence(collection, authored, backing, expected_points):
    assert len(collection.objects) == 3
    manifest = json.loads(collection["reachin_independent_bilateral"])["manifest"]
    assert manifest["inner_to_outer"] == ["right.mist", "left.charcoal"]
    seen_materials, seen_images, pieces = set(), set(), {}
    for obj in collection.objects:
        if "reachin_bilateral_body" in obj:
            assert obj == backing and obj["reachin_bilateral_body"] == "cc0_female_standard"
            exact_body(obj.data)
            continue
        record = json.loads(obj["reachin_bilateral_item"])
        item = authored[record["item_id"]]
        entry = next(e for e in manifest["items"] if e["item_id"] == record["item_id"])
        assert record["design_id"] == item["design_id"] == entry["design_id"]
        assert record["side"] == item["side"] == entry["side"]
        assert record["material_slot_id"] == f"mat::{item['item_id']}" and record["lod"] == 0
        lod = entry["meshes"][0]
        assert tuple(obj.location) == (0, 0, 0)
        assert len(obj.data.vertices) == lod["vertex_count"] and len(obj.data.polygons) == lod["triangle_count"]
        assert all((v.co.x > 0) == (record["side"] == "left") for v in obj.data.vertices)
        assert crc_indices(obj.data) == lod["indices_sha256"]
        assert [tuple(v.co) for v in obj.data.vertices] == expected_points[record["side"]]
        assert obj.data.uv_layers.get("UVMap") and obj.data.has_custom_normals
        assert obj.data.attributes.get("reachin_tangent") and not obj.modifiers
        material, = obj.data.materials
        assert material.get("reachin_managed") and material not in seen_materials
        seen_materials.add(material)
        images = [node.image for node in material.node_tree.nodes if node.type == "TEX_IMAGE"]
        assert len(images) >= 5 and all(im.packed_file and im not in seen_images for im in images)
        seen_images.update(images)
        piece_info = json.loads(material["reachin_optics_capabilities"])
        assert piece_info["optics_v1_input"] == "verified_abi_v1"
        pieces[record["side"]] = obj
    assert set(pieces) == {"left", "right"}
    assert manifest["items"][0]["material_slot"]["base_color"] != manifest["items"][1]["material_slot"]["base_color"]
    return pieces


def run():
    OUT.mkdir(parents=True)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, bilateral, multi_item_abi

    assert Path(bilateral.__file__).resolve().parent.parent == (Path(bpy.utils.user_resource("SCRIPTS")) / "addons").resolve()
    lib, chosen, _info = abi.load_library()
    assert hashlib.sha256(chosen.read_bytes()).digest() == hashlib.sha256(LIB.read_bytes()).digest()
    original = bpy.context.object
    original["original"] = "untouched"
    original.hide_render = True
    before = scene_state(lib, original)

    def recipe(color, denier, s_end):
        r = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_text())
        r["silhouette"].update(cut_type="over_knee", s_end=s_end, open_toe=True)
        r["textile"].update(base_color=color, top_color=color, denier=denier)
        r["export"].update(fit_basis="target_neutral", macro_resolution=256, export_lods=True)
        return r

    authored = {
        "left.charcoal": {"item_id": "left.charcoal", "design_id": "charcoal",
                          "side": "left", "visible": True, "recipe": recipe([.035, .025, .045], 34, .62),
                          "required_textures": ["base_color", "optics_v1"]},
        "right.mist": {"item_id": "right.mist", "design_id": "mist",
                       "side": "right", "visible": True, "recipe": recipe([.55, .37, .48], 58, .57),
                       "required_textures": ["base_color", "optics_v1"]},
    }
    request = {
        "contract_version": 1,
        "space_transform": copy.deepcopy(bilateral.SPACE),
        "items": list(authored.values()),
        "inner_to_outer": list(reversed(authored)),
    }
    path = OUT / "independent.json"
    path.write_text(json.dumps(request))
    with multi_item_abi.generate(lib, request) as bundle:
        expected_points = {
            side: [(x, -z, y) for x, y, z in bundle.copy_item(f"{side}.{name}", {})[1]["positions"]]
            for side, name in (("left", "charcoal"), ("right", "mist"))
        }
    assert operation(path) == {"FINISHED"}
    after = scene_state(lib, original)
    assert before[1:] == after[1:]
    collection, = [c for c in bpy.context.scene.collection.children if bilateral.COLLECTION_PROP in c]
    backing, = [o for o in collection.objects if bilateral.BODY_PROP in o]
    pieces = mesh_evidence(collection, authored, backing, expected_points)
    for case, mutate, message in [
        ("same-side", lambda v: v["items"][1].update(side="left"), "one explicit left item"),
        ("unresolved", lambda v: v.update(layering_mode="independent_unresolved"), "Unresolved layering"),
        ("wrong-space", lambda v: v["space_transform"].update(host_up="y_up"), "meter-space declaration"),
        ("wrong-body", lambda v: v["items"][1]["recipe"]["pose"].update(
            mannequin="cc0_female_athletic"), "shared bundled Standard"),
        ("duplicate-identity", lambda v: v["items"][1].update(item_id="left.charcoal"), "unique item IDs"),
        ("crotch", lambda v: v["items"][0]["recipe"]["silhouette"].update(
            cut_type="pantyhose"), "Shared-crotch"),
        ("actual-core", lambda v: v["items"][1]["recipe"]["export"].update(
            optics_v1=False), "requires optics_v1"),
    ]:
        candidate = copy.deepcopy(request)
        mutate(candidate)
        bad_path = OUT / (case + ".json")
        bad_path.write_text(json.dumps(candidate))
        refuse(bad_path, message, lib, original)
    bad_path = OUT / "duplicate-key.json"
    bad_path.write_text(path.read_text().replace('{"contract_version"', '{"contract_version":1,"contract_version"', 1))
    refuse(bad_path, "Duplicate request field: contract_version", lib, original)

    class NoBodyLibrary:
        def __getattr__(self, name):
            if name == "reachin_multi_item_borrow_bilateral_body_v1":
                raise AttributeError(name)
            return getattr(lib, name)

    with patch.object(abi, "load_library", return_value=(NoBodyLibrary(), chosen, {})):
        refuse(path, "Core lacks reachin_multi_item_borrow_bilateral_body_v1", lib, original)

    build_material = bilateral.materials.on_stocking_generated
    calls = 0

    def fail_second(*args, **kwargs):
        nonlocal calls
        calls += 1
        result = build_material(*args, **kwargs)
        if calls == 2:
            raise ValueError("injected second material failure")
        return result

    with patch.object(bilateral.materials, "on_stocking_generated", side_effect=fail_second):
        refuse(path, "injected second material failure", lib, original)
    assert calls == 2

    configure_render()
    changed = {}
    for distance, scale in (("near", 1.20), ("far", 2.00)):
        bpy.context.scene.camera.data.ortho_scale = scale
        baseline = render(distance + "-both")
        for side, obj in pieces.items():
            obj.hide_render = True
            comparison = render(f"{distance}-without-{side}")
            obj.hide_render = False
            changed[(distance, side)] = compare(baseline, comparison, side)
            assert changed[(distance, side)] > 100, changed
    saved = OUT / "bilateral.blend"
    collection_name = collection.name
    bpy.ops.wm.save_as_mainfile(filepath=str(saved))
    path.unlink()
    bpy.ops.wm.open_mainfile(filepath=str(saved))
    saved_collection = bpy.data.collections[collection_name]
    reopened_body, = [o for o in saved_collection.objects if bilateral.BODY_PROP in o]
    mesh_evidence(saved_collection, authored, reopened_body, expected_points)
    reopened = render("far-reopened")
    assert reopened == baseline
    print("BLENDER53_INDEPENDENT_BILATERAL_PASS", json.dumps({
        "body_vertices": 3900, "body_triangles": 7796, "piece_count": 2, "rejects": 10,
        "changed_pixels": {f"{distance}_{side}": count for (distance, side), count in changed.items()},
        "packed_reopen_rgb_max_delta": 0.0,
    }), flush=True)


if __name__ == "__main__":
    run()
