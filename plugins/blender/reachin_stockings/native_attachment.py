"""Versioned, explicit native LOD0 attachment using the shared production core."""

from __future__ import annotations

import json
import math
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

from . import abi, geometry, materials
from .native_source import require, sample
from .recipe import compute_micro_normal_scale, parse_recipe_json

MANIFEST_SCHEMA = "reachin-blender-bind.v1"
ATTACHMENT_SCHEMA = "reachin-native-attachment.v1"
MAX_MANIFEST_BYTES = 1024 * 1024
ATTACHMENT_PROP = "reachin_native_attachment"
SOURCE_PROP = "reachin_native_attachment_source"
HOST_FROM_CANONICAL = Matrix(((1, 0, 0, 0), (0, 0, -1, 0),
                              (0, 1, 0, 0), (0, 0, 0, 1)))


def _unique_fields(pairs):
    result = {}
    for name, value in pairs:
        require(name not in result, f"duplicate manifest field: {name}")
        result[name] = value
    return result


def _bad_constant(value):
    raise ValueError(f"non-finite manifest value: {value}")


def load_manifest(filepath):
    require(filepath and "\0" not in filepath, "select a local binding manifest JSON")
    if filepath.startswith("//"):
        require(bpy.data.filepath and Path(bpy.data.filepath).is_absolute(),
                "save the .blend before using a relative binding manifest")
        filepath = bpy.path.abspath(filepath)
    path = Path(filepath)
    require(path.is_absolute() and not filepath.startswith(("\\", "//"))
            and not path.is_symlink() and path.is_file(), "expected a local regular manifest file")
    with path.open("rb") as source:
        raw = source.read(MAX_MANIFEST_BYTES + 1)
    require(0 < len(raw) <= MAX_MANIFEST_BYTES, "binding manifest exceeds byte limit")
    document = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique_fields,
                          parse_constant=_bad_constant)
    require(isinstance(document, dict)
            and set(document) == {"schema", "semantic", "rig"}
            and document["schema"] == MANIFEST_SCHEMA, "invalid binding manifest schema")
    semantic, manifest = document["semantic"], document["rig"]
    require(isinstance(semantic, dict) and isinstance(manifest, dict)
            and set(manifest) == {"rig_id", "rig_revision", "topology_sha256",
                                  "joint_sides", "vertex_sides"},
            "invalid declared semantic or rig fields")
    return semantic, manifest


def selected_pair(context):
    require(context.mode == "OBJECT" and len(context.selected_objects) == 2,
            "select exactly one source Mesh and its Armature in Object Mode")
    arm, body = sorted(context.selected_objects, key=lambda obj: obj.type)
    require((arm.type, body.type) == ("ARMATURE", "MESH")
            and all(o.library is None and o.data.library is None and len(o.users_scene) == 1
                    for o in (arm, body))
            and GEOMETRY_OWNER_KEYS.isdisjoint(body.keys()),
            "select a local original Mesh and its Armature in one scene")
    return body, arm


GEOMETRY_OWNER_KEYS = frozenset({ATTACHMENT_PROP, "reachin_stockings_meta"})


def _material_inputs(handle, knit_axis):
    textures = {name: handle.texture_u8(kind) for name, kind in (
        ("base_color", abi.REACHIN_TEXTURE_BASE_COLOR),
        ("normal", abi.REACHIN_TEXTURE_NORMAL),
        ("orm", abi.REACHIN_TEXTURE_ORM),
        ("micro_detail_normal", abi.REACHIN_TEXTURE_MICRO_DETAIL_NORMAL),
        ("optics_v1", abi.REACHIN_TEXTURE_OPTICS_V1),
    )}
    textures["displacement_u16"] = handle.displacement_u16()
    if knit_axis:
        axis = handle.texture_u8(abi.REACHIN_TEXTURE_MICRO_KNIT_AXIS)
        require(axis is not None, "knit axis unavailable for this recipe")
        textures["micro_knit_axis"] = axis
    return textures


def _install_rig(obj, body, arm, lod0, rows, side):
    bones = {b["rs_id"]: b for b in arm.data.bones}
    groups = {uid: obj.vertex_groups.new(name=bone.name) for uid, bone in bones.items()
              if bone.use_deform}
    shape_keys = body.data.shape_keys
    targets = {}
    if shape_keys:
        obj.shape_key_add(name=shape_keys.reference_key.name)
        for source in list(shape_keys.key_blocks)[1:]:
            key = obj.shape_key_add(name=source.name, from_mix=False)
            require(key.name == source.name, f"conflicting shape name: {source.name}")
            key.slider_min, key.slider_max = source.slider_min, source.slider_max
            driver = key.driver_add("value").driver
            driver.type = "AVERAGE"
            target = driver.variables.new()
            target.type = "SINGLE_PROP"
            target.targets[0].id_type = "KEY"
            target.targets[0].id = shape_keys
            target.targets[0].data_path = source.path_from_id("value")
            targets[source.name] = key
    for i, (point, row) in enumerate(zip(lod0["positions"], rows, strict=True)):
        require(row["side"] == side and row["status"] == {"state": "bound"}
                and row["provenance"]["kind"] == "tangent_split_from_raw",
                "invalid render-vertex binding")
        weights = row["influences"]
        ids = [w["joint_id"] for w in weights]
        require(len(ids) == len(set(ids)) and all(i in groups for i in ids)
                and all(0 < w["weight"] <= 1 for w in weights)
                and abs(math.fsum(w["weight"] for w in weights) - 1.0) <= 1e-6,
                "invalid deform weights")
        for weight in weights:
            groups[weight["joint_id"]].add([i], weight["weight"], "REPLACE")
        for delta in row["shape_deltas"]:
            require(delta["normal_delta"] is None, "shape normal deltas unsupported")
            p = [x + d for x, d in zip(point, delta["position_delta"], strict=True)]
            require(all(math.isfinite(v) for v in p), "nonfinite shape position")
            targets[delta["target_id"]].data[i].co = HOST_FROM_CANONICAL @ Vector(p)
    modifier = obj.modifiers.new("Reachin source armature", "ARMATURE")
    modifier.object = arm
    modifier.use_vertex_groups = True
    modifier.use_bone_envelopes = False
    modifier.use_deform_preserve_volume = False


def attach(context, lib, recipe_json, filepath, side, *, knit_axis=False):
    """Create a separate posed output or leave the existing scene unchanged."""
    require(bpy.app.version[:2] == (5, 3), "native attachment requires Blender 5.3")
    require(side in ("left", "right"), "select Left or Right explicitly")
    body, arm = selected_pair(context)
    require(not any(obj.get(SOURCE_PROP) == body and obj.get("reachin_attachment_side") == side
                    for obj in context.scene.objects),
            "a native attachment already exists for this source and side")
    semantic, manifest = load_manifest(filepath)
    context.view_layer.update()
    probe, _observed = sample(context, body, arm, semantic, manifest)
    probe["version"] = 1
    recipe = parse_recipe_json(recipe_json)
    with abi.generate_native_attachment(lib, recipe_json, probe, side) as handle:
        info, lod0, receipt = handle.info(), handle.lod0_mesh(), handle.native_attachment_receipt()
        binding = receipt["binding"]
        require(info["lod_count"] == 1 and lod0["has_tangents"] and lod0["topology_matches"]
                and receipt["schema"] == ATTACHMENT_SCHEMA and receipt["side"] == side
                and receipt["semantic_revision"] == semantic["semantic_revision"]
                and binding["version"] == 1 and binding["lod"] == 0
                and binding["rig_id"] == manifest["rig_id"]
                and binding["rig_revision"] == manifest["rig_revision"]
                and binding["source_topology_sha256"] == manifest["topology_sha256"]
                and binding["bound_count"] == len(lod0["positions"]) == len(binding["vertices"])
                and binding["unavailable_count"] == 0, "inconsistent native attachment receipt")
        textures = _material_inputs(handle, knit_axis)
        material_data = handle.material()
    micro_scale = compute_micro_normal_scale(
        recipe, info["texture_resolution"],
        has_reference=bool(info["result_flags"] & abi.REACHIN_RESULT_HAS_REFERENCE),
    )

    name = f"{body.name} · Reachin {side} LOD0"
    mesh = geometry.build_native_mesh(name, lod0, HOST_FROM_CANONICAL)
    obj = None
    try:
        require(len(mesh.polygons) == lod0["triangle_count"], "invalid output triangle count")
        obj = bpy.data.objects.new(name, mesh)
        _install_rig(obj, body, arm, lod0, binding["vertices"], side)
        materials.on_stocking_generated(
            obj, material_data, info, textures, True,
            bool(info["result_flags"] & abi.REACHIN_RESULT_NORMAL_DX), micro_scale,
        )
        obj[SOURCE_PROP] = body
        obj["reachin_attachment_side"] = side
        obj[ATTACHMENT_PROP] = json.dumps({
            "schema": ATTACHMENT_SCHEMA,
            "lod": 0,
            "side": side,
            "source_rig_sha256": binding["source_rig_sha256"],
            "source_topology_sha256": binding["source_topology_sha256"],
            "rig_id": binding["rig_id"],
            "rig_revision": binding["rig_revision"],
            "semantic_revision": receipt["semantic_revision"],
            "vertices": binding["bound_count"],
            "triangles": lod0["triangle_count"],
            "shape_order": "relative_shape_keys_then_linear_armature",
        }, allow_nan=False)
        context.collection.objects.link(obj)
        context.view_layer.update()
    except Exception:
        linked_materials = list(mesh.materials)
        if obj is not None:
            bpy.data.objects.remove(obj, do_unlink=True)
        bpy.data.meshes.remove(mesh)
        for material in linked_materials:
            if material is not None:
                materials.discard_unused_material(material)
        raise
    return obj
