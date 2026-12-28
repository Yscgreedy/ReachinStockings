"""Actual installed Blender 5.3 selected-body pose fit gate (public CC0 fixtures)."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import sys

import bpy
from mathutils import Matrix, Quaternion, Vector


HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
FIXTURES = runpy.run_path(str(HERE / "test_blender_addon.py"))
MANNEQUINS = REPO / "crates/reachin-body/assets/mannequins"


def mesh_content(mesh):
    return (
        tuple(tuple(v.co) for v in mesh.vertices),
        tuple(tuple(p.vertices) for p in mesh.polygons),
        tuple(tuple(u.vector) for u in mesh.uv_layers.active.uv) if mesh.uv_layers.active else (),
    )


def result_content(obj):
    assert obj.reachin_stockings.source_object is not None
    return (
        mesh_content(obj.data), obj.reachin_stockings.recipe_json,
        tuple(tuple(row) for row in obj.matrix_world),
        tuple(sorted((node.label, node.image.colorspace_settings.name,
                      hashlib.sha256(node.image.packed_file.data).hexdigest())
                     for mat in obj.data.materials if mat and mat.node_tree
                     for node in mat.node_tree.nodes if node.type == "TEX_IMAGE" and node.image)),
    )


def stable_state(source):
    settings = bpy.context.scene.reachin_stockings
    obj = source.reachin_stockings.generated_object
    return (
        source.as_pointer(), source.data.as_pointer(), mesh_content(source.data),
        tuple(tuple(row) for row in source.matrix_world),
        (obj.as_pointer(), obj.data.as_pointer(), result_content(obj), obj["reachin_stockings_meta"])
        if obj else None,
        settings.last_generation_summary, settings.last_material_summary, settings.last_warnings,
        settings.last_abi_status, settings.recipe_json,
        bpy.context.active_object.as_pointer(),
        tuple(sorted(o.as_pointer() for o in bpy.context.selected_objects)),
        tuple(frozenset(x.as_pointer() for x in collection) for collection in (
            bpy.data.objects, bpy.data.meshes, bpy.data.materials, bpy.data.images,
            bpy.data.node_groups, bpy.data.collections,
        )),
    )


def selected(source):
    bpy.ops.object.select_all(action="DESELECT")
    source.select_set(True)
    bpy.context.view_layer.objects.active = source
    bpy.context.view_layer.update()


def readback(source, *, required=False):
    assert bpy.ops.reachin.generate_stocking(strict_pose_fit=required) == {"FINISHED"}
    output = source.reachin_stockings.generated_object
    meta = json.loads(output["reachin_stockings_meta"])
    assert output.reachin_stockings.source_object == source
    receipt = meta["selected_pose_fit"]
    assert receipt["required"] is required and receipt["depth_threshold_m"] == 0.00015
    assert receipt["vertex_count"] == len(output.data.vertices)
    return output, receipt


def reject(source, text, library):
    before = stable_state(source)
    try:
        status = bpy.ops.reachin.generate_stocking(strict_pose_fit=True)
    except RuntimeError as exc:
        assert text in str(exc), str(exc)
    else:
        assert status == {"CANCELLED"}, status
    assert stable_state(source) == before
    assert library.reachin_live_handle_count() == 0
    print(f"SELECTED_POSE_FIT_REJECT {text}", flush=True)


def normalise_body(body):
    positions = [v.co.copy() for v in body.data.vertices]
    center = (min(p.x for p in positions) + max(p.x for p in positions)) * 0.5
    floor = min(p.z for p in positions)
    for v, point in zip(body.data.vertices, positions):
        v.co = (point.x - center, point.y, point.z - floor)
    body.data.update()


def bend_lower_leg(body):
    # Synthetic smooth bend of the public neutral Generic mesh. This is a
    # static regression stressor, not the owner's archived scene or a rig.
    for vertex in body.data.vertices:
        point = vertex.co.copy()
        weight = min(1.0, max(0.0, (0.58 - point.z) / 0.16))
        angle = 0.8 * weight * weight * (3.0 - 2.0 * weight)
        pivot = Vector((-0.12 if point.x < 0 else 0.12, 0.0, 0.50))
        vertex.co = pivot + Quaternion((1, 0, 0), angle) @ (point - pivot)
    body.data.update()
    bpy.context.view_layer.update()


def check_kernel(pose_fit):
    edge = 0.01
    coords = [
        (-edge, -edge, -edge), (edge, -edge, -edge),
        (edge, edge, -edge), (-edge, edge, -edge),
        (-edge, -edge, edge), (edge, -edge, edge),
        (edge, edge, edge), (-edge, edge, edge),
    ]
    faces = [
        (0, 3, 2), (0, 2, 1), (4, 5, 6), (4, 6, 7), (0, 1, 5), (0, 5, 4),
        (1, 2, 6), (1, 6, 5), (2, 3, 7), (2, 7, 6), (3, 0, 4), (3, 4, 7),
    ]

    def audit(faces, points, coords=coords):
        return pose_fit.inspect(
            [x for p in coords for x in p], [i for f in faces for i in f], points
        )

    points = [(0, 0, 0), (edge - 0.000149, 0, 0), (edge, 0, 0), (edge + 0.0004, 0, 0)]
    result = audit(faces, points)
    assert result.status == "deep_vertices"
    assert (result.deep_vertices, result.near_surface_vertices, result.ambiguous_vertices) == (1, 2, 0)
    assert abs(result.deepest_m - edge) < 1e-7
    assert audit([f[::-1] for f in faces], points) == result  # Parity is not nearest-normal sign.
    for invalid in (faces[:-1], [faces[0][::-1], *faces[1:]], [*faces, faces[0]]):
        assert audit(invalid, points).status == "unavailable"
    # Two otherwise closed shells sharing an index have disconnected fans at that vertex.
    other = [(-3 * edge, -edge, -edge), (-3 * edge, -3 * edge, -edge), (-edge, -3 * edge, -edge),
             (-edge, -edge, -3 * edge), (-3 * edge, -edge, -3 * edge),
             (-3 * edge, -3 * edge, -3 * edge), (-edge, -3 * edge, -3 * edge)]
    joined = [*faces, *(tuple(0 if i == 0 else i + 7 for i in f) for f in faces)]
    assert audit(joined, points, [*coords, *other]).status == "unavailable"
    return result.receipt()


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--lib", type=Path, required=True)
    cli.add_argument("--out", type=Path, required=True)
    args = cli.parse_args(sys.argv[sys.argv.index("--") + 1:])
    assert bpy.app.version[:2] == (5, 3)
    os.environ.pop("REACHIN_FFI_LIB", None)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](out / "addon.zip", args.lib)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, pose_fit

    library, path, _ = abi.load_library("")
    path = Path(path)
    assert Path(pose_fit.__file__).resolve().is_relative_to(path.parents[2])
    assert hashlib.sha256(path.read_bytes()).digest() == hashlib.sha256(args.lib.read_bytes()).digest()
    cfg = bpy.context.scene.reachin_stockings
    cfg.body_mode = "SELECTED_MESH"
    cfg.rebuild_material = True
    kernel = check_kernel(pose_fit)

    def build_body(file, label, recipe):
        body = FIXTURES["load_obj_z_up"](MANNEQUINS / file, label)
        normalise_body(body)
        selected(body)
        data = json.loads((REPO / "validation/asset-v1" / recipe).read_text(encoding="utf-8"))
        data["export"].update(macro_resolution=256, micro_resolution=128)
        authored = out / f"{label}.rsk.json"
        authored.write_text(json.dumps(data, allow_nan=False), encoding="utf-8")
        assert bpy.ops.reachin.load_recipe_json(filepath=str(authored)) == {"FINISHED"}
        return body

    standard = build_body("cc0_female_lower.obj", "Standard", "black.rsk.json")
    first, standard_receipt = readback(standard)
    assert standard_receipt["status"] == "no_deep_vertices", standard_receipt
    content = result_content(first)
    repeat, _ = readback(standard, required=True)
    assert first == repeat and result_content(repeat) == content and content[-1]
    assert library.reachin_live_handle_count() == 0

    generic = build_body("cc0_female_generic_lower.obj", "Generic", "mist-tangent97.rsk.json")
    first, generic_receipt = readback(generic, required=True)
    assert generic_receipt["status"] == "no_deep_vertices", generic_receipt

    # Preserve the metric geometry with positive nonuniform scale and scene
    # units, while the object's pose in world coordinates is changed.
    scene = bpy.context.scene
    scene.unit_settings.scale_length = 0.5
    object_scales = (2.0, 1.0, 4.0)
    metric_scales = tuple(s * scene.unit_settings.scale_length for s in object_scales)
    original = [v.co.copy() for v in generic.data.vertices]
    for v, co in zip(generic.data.vertices, original):
        v.co = tuple(co[i] / metric_scales[i] for i in range(3))
    generic.data.update()
    generic.matrix_world = (
        Matrix.Translation((3.0, -1.0, 2.0))
        @ Matrix.Rotation(0.25, 4, "Z")
        @ Matrix.Diagonal((*object_scales, 1.0))
    )
    bpy.context.view_layer.update()
    _, transformed = readback(generic, required=True)
    assert transformed["status"] == "no_deep_vertices", transformed
    bpy.context.view_layer.update()
    model = generic.reachin_stockings.generated_object.matrix_world
    assert max(abs(model[i][j] - generic.matrix_world[i][j])
               for i in range(4) for j in range(4)) < 1e-6

    scene.unit_settings.scale_length = 1.0
    generic.matrix_world = Matrix.Identity(4)
    for v, co in zip(generic.data.vertices, original):
        v.co = co
    generic.data.update()
    selected(generic)
    modifier = generic.modifiers.new("Unevaluated Source Deformation", "SMOOTH")
    reject(generic, "apply the intended geometry", library)
    generic.modifiers.remove(modifier)
    bpy.context.view_layer.update()
    generic.shape_key_add(name="Basis")
    key = generic.shape_key_add(name="Unevaluated Shape")
    key.data[0].co.x += 0.01
    key.value = 1.0
    bpy.context.view_layer.update()
    reject(generic, "bake active shape keys", library)
    generic.shape_key_clear()
    bpy.context.view_layer.update()

    # Force a viable old committed object to remain while its source is posed.
    bend_lower_leg(generic)
    reject(generic, "inside by body ray parity", library)
    output, bent = readback(generic)
    assert output == first and bent["status"] == "deep_vertices" and bent["deep_vertices"] > 50, bent
    assert "inside by body ray parity" in cfg.last_warnings
    assert bent["deepest_m"] > 0.001
    assert library.reachin_live_handle_count() == 0

    source_data = generic.data
    open_mesh = bpy.data.meshes.new("Open Source Control")
    open_mesh.from_pydata([v.co for v in source_data.vertices], [],
                         [tuple(p.vertices) for p in source_data.polygons][1:])
    open_mesh.update()
    open_body = bpy.data.objects.new("Open Source Control", open_mesh)
    scene.collection.objects.link(open_body)
    selected(open_body)
    reject(open_body, "source must be one closed", library)

    report = {"kernel": kernel, "standard": standard_receipt, "generic": generic_receipt,
              "transformed": transformed, "bent": bent, "atomic_negatives": 4}
    (out / "selected_pose_fit_receipt.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("BLENDER53_SELECTED_POSE_FIT_PASS " + json.dumps(report), flush=True)


if __name__ == "__main__":
    main()
