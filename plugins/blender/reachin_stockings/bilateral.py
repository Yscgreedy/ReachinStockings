"""Installed static bilateral delivery; never interprets overlap as layering."""

from __future__ import annotations

import hashlib
import json
import math
import stat
import struct
from pathlib import Path

import bpy

from . import abi, geometry, materials, multi_item_abi
from .recipe import compute_micro_normal_scale, parse_recipe_json

BODY_ID = "cc0_female_standard"
REQUEST_LIMIT = 64 * 1024
COLLECTION_PROP = "reachin_independent_bilateral"
ITEM_PROP = "reachin_bilateral_item"
BODY_PROP = "reachin_bilateral_body"
IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
SPACE = {
    "source_units": "m",
    "source_up": "y_up",
    "source_handedness": "right_handed",
    "canonical_from_source": IDENTITY,
    "host_units": "m",
    "host_up": "z_up",
    "host_handedness": "right_handed",
    "host_from_canonical": [1, 0, 0, 0, 0, 0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1],
}
TEXTURE_KINDS = {
    "base_color": abi.REACHIN_TEXTURE_BASE_COLOR,
    "normal": abi.REACHIN_TEXTURE_NORMAL,
    "orm": abi.REACHIN_TEXTURE_ORM,
    "micro_detail_normal": abi.REACHIN_TEXTURE_MICRO_DETAIL_NORMAL,
    "optics_v1": abi.REACHIN_TEXTURE_OPTICS_V1,
}


def _require(condition, message):
    if not condition:
        raise ValueError(message)


def _unique_fields(pairs):
    result = {}
    for name, value in pairs:
        _require(name not in result, f"Duplicate request field: {name}")
        result[name] = value
    return result


def _nonfinite(value):
    raise ValueError(f"Nonfinite request value: {value}")


def _read_request(filepath):
    _require(filepath and "\0" not in filepath, "Select a local multi-item v1 request")
    if filepath.startswith("//"):
        _require(bpy.data.filepath and Path(bpy.data.filepath).is_absolute(),
                 "Save the .blend before using a relative request path")
        filepath = bpy.path.abspath(filepath)
    path = Path(filepath)
    _require(path.is_absolute() and not filepath.startswith(("//", "\\"))
             and stat.S_ISREG(path.lstat().st_mode), "Expected a local regular request file")
    with path.open("rb") as stream:
        raw = stream.read(REQUEST_LIMIT + 1)
    _require(0 < len(raw) <= REQUEST_LIMIT, "Multi-item request exceeds byte limit")
    return json.loads(raw.decode("utf-8"), object_pairs_hook=_unique_fields,
                      parse_constant=_nonfinite)


def _valid_id(value):
    return (isinstance(value, str) and 0 < len(value.encode("utf-8")) <= 256
            and value.isprintable() and not any(ch.isspace() for ch in value))


def _validate_request(request):
    _require(isinstance(request, dict), "Expected a multi-item request object")
    _require(type(request.get("contract_version")) is int and request["contract_version"] == 1,
             "Expected multi-item contract v1")
    _require(request.get("space_transform") == SPACE, "Expected the Blender meter-space declaration")
    _require(request.get("layering_mode", "disjoint_or_single") == "disjoint_or_single",
             "Unresolved layering is unsupported")
    items = request.get("items")
    _require(isinstance(items, list) and len(items) == 2
             and all(isinstance(item, dict) for item in items)
             and sorted(str(item.get("side")) for item in items) == ["left", "right"],
             "Expected exactly one explicit left item and one explicit right item")
    order = request.get("inner_to_outer")
    by_id = {}
    for item in items:
        item_id = item.get("item_id")
        _require(_valid_id(item_id) and _valid_id(item.get("design_id")) and item_id not in by_id,
                 "Expected unique item IDs and valid design IDs")
        _require(item.get("visible") is True, "Both independent items must be visible on generation")
        required = item.get("required_textures", [])
        _require(isinstance(required, list)
                 and all(isinstance(kind, str) and kind in TEXTURE_KINDS for kind in required)
                 and item.get("knit_coordinates") is None, "Unsupported required host texture or knit chart")
        recipe = parse_recipe_json(json.dumps(item.get("recipe"), allow_nan=False))
        pose = recipe.get("pose", {})
        export = recipe.get("export", {})
        _require(isinstance(pose, dict) and pose.get("mannequin", BODY_ID) == BODY_ID
                 and not recipe.get("body_mesh_required") and recipe.get("body_mesh_path") is None
                 and recipe.get("body_input") is None, "Expected the shared bundled Standard mannequin")
        _require(pose.get("preset", "relaxed") == "relaxed" and not pose.get("animate_walk")
                 and all(pose.get(key, 0) == 0 for key in ("knee_bend", "hip_shift", "heel_arch"))
                 and export.get("fit_basis") == "target_neutral", "Expected a neutral bind-pose recipe")
        _require(all(type(export.get(key, default)) is int and minimum <= export.get(key, default) <= 1024
                     for key, default, minimum in (("macro_resolution", 1024, 256),
                                                   ("micro_resolution", 256, 64))),
                 "Bilateral texture resolutions: macro 256–1024, micro 64–1024")
        _require(recipe.get("silhouette", {}).get("cut_type") != "pantyhose"
                 and not recipe.get("accessories"), "Shared-crotch cuts and accessories are unsupported")
        by_id[item_id] = item
    _require(isinstance(order, list) and len(order) == 2
             and all(isinstance(item_id, str) for item_id in order)
             and set(order) == set(by_id), "Expected an explicit permutation of the two item IDs")
    return by_id


def _validate_lod(lod, receipt, side):
    points, indices = lod["positions"], lod["indices"]
    # All geometry and texture bytes are copied while the bundle is live;
    # validate the host-consumed subset against the same item's receipt.
    _require(lod["has_tangents"] and lod["topology_matches"]
             and receipt["lod"] == 0 and receipt["has_tangents"] and receipt["topology_matches"]
             and len(points) == receipt["vertex_count"] and len(indices) == 3 * receipt["triangle_count"]
             and points and indices and min(indices) >= 0 and max(indices) < len(points),
             "Invalid LOD0 geometry receipt")
    _require(all(all(map(math.isfinite, p)) and (p[0] > 0 if side == "left" else p[0] < 0)
                 for p in points), "Stocking geometry crossed the canonical leg domain")
    position_bytes = b"".join(struct.pack("<3f", *p) for p in points)
    index_bytes = struct.pack(f"<{len(indices)}I", *indices)
    _require(hashlib.sha256(position_bytes).hexdigest() == receipt["positions_sha256"]
             and hashlib.sha256(index_bytes).hexdigest() == receipt["indices_sha256"],
             "Stocking geometry does not match its ABI digest")


def _validate_material(info, material, textures, entry, recipe):
    slot = entry["material_slot"]
    _require(slot["slot_id"] == f"mat::{entry['item_id']}"
             and all(abs(a - b) <= 1e-6 for a, b in zip(
                 slot["base_color"], material["base_color"], strict=True,
             )) and abs(slot["denier"] - material["stocking_ext"]["denier"]) <= 1e-5,
             "Material does not match its ABI slot")
    by_kind = {tex["kind"]: tex for tex in entry["textures"]}
    _require(len(by_kind) == len(entry["textures"]), "Duplicate texture receipts")
    optics = recipe["export"].get("optics_v1", False)
    _require(bool(info["result_flags"] & abi.REACHIN_RESULT_HAS_OPTICS_V1) == optics
             and (textures["optics_v1"] is not None) == optics,
             "Optics V1 availability does not match the recipe")
    for kind in TEXTURE_KINDS:
        if kind == "optics_v1" and not optics:
            continue
        actual = textures[kind]
        expected = by_kind[kind]
        expected_cs = "srgb_rgb_linear_a" if kind == "base_color" else "linear"
        _require(actual is not None
                 and all(actual[k] == expected[k] for k in ("width", "height", "channels"))
                 and expected["color_space"] == expected_cs
                 and actual["color_space"] == int(expected_cs == "srgb_rgb_linear_a")
                 and hashlib.sha256(actual["bytes"]).hexdigest() == expected["sha256"],
                 f"Texture does not match its ABI digest: {kind}")
    disp = textures["displacement_u16"]
    expected = entry["displacement"]
    _require(disp is not None and all(disp[k] == expected[k] for k in ("width", "height"))
             and hashlib.sha256(struct.pack(f"<{len(disp['values'])}H", *disp["values"])).hexdigest()
             == expected["sha256_u16_le"], "Displacement does not match its ABI digest")


def _copy_outputs(lib, request, by_id):
    with multi_item_abi.generate(lib, request) as bundle:
        manifest = bundle.manifest()
        order = request["inner_to_outer"]
        _require(isinstance(manifest, dict) and manifest.get("contract_version") == 1
                 and manifest.get("space_transform") == SPACE and manifest.get("inner_to_outer") == order
                 and not manifest["capabilities"]["degradations"] and bundle.ids() == order
                 and len(manifest["items"]) == 2, "Unexpected independent bilateral ABI manifest")
        pieces = []
        for i, item_id in enumerate(order):
            entry, requested = manifest["items"][i], by_id[item_id]
            _require(entry["item_id"] == item_id and entry["design_id"] == requested["design_id"]
                     and entry["side"] == requested["side"] and entry["visible"] is True
                     and entry["layer_order"] == i and entry["ownership_namespace"] == f"item::{item_id}",
                     "ABI item identity / visibility / side mismatch")
            info, lod, material, textures = bundle.copy_item(item_id, TEXTURE_KINDS)
            recipe = requested["recipe"]
            _validate_lod(lod, entry["meshes"][0], entry["side"])
            _validate_material(info, material, textures, entry, recipe)
            scale = compute_micro_normal_scale(
                recipe, info["texture_resolution"],
                has_reference=bool(info["result_flags"] & abi.REACHIN_RESULT_HAS_REFERENCE),
            )
            pieces.append((entry, lod, material, info, textures, scale))
        body = bundle.copy_body()
    return manifest, body, pieces


def _make_body(body, transform):
    points, normals, indices = body
    _require(all(all(map(math.isfinite, p)) for p in (*points, *normals))
             and min(indices) >= 0 and max(indices) < len(points), "Invalid shared mannequin geometry")
    mesh = bpy.data.meshes.new("Reachin Neutral Standard")
    try:
        axes = tuple(tuple(row[:3]) for row in transform[:3])

        def rotate(p):
            return tuple(sum(x * y for x, y in zip(axis, p)) for axis in axes)

        mesh.from_pydata([rotate(p) for p in points], [],
                         [indices[i:i + 3] for i in range(0, len(indices), 3)])
        mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
        mesh.normals_split_custom_set_from_vertices([rotate(n) for n in normals])
        mesh.update()
    except Exception:
        bpy.data.meshes.remove(mesh)
        raise
    return mesh


def generate(context, lib, filepath):
    """Stage one collection, a single backing and two private materials before publishing."""
    _require(context.mode == "OBJECT" and bpy.app.version[:2] == (5, 3),
             "Independent bilateral generation requires Blender 5.3 Object Mode")
    _require(context.scene.library is None and context.scene.unit_settings.scale_length == 1,
             "Use a local scene with one meter per Blender unit")
    request = _read_request(filepath)
    by_id = _validate_request(request)
    manifest, body, pieces = _copy_outputs(lib, request, by_id)
    transform = geometry._matrix_from_cols(SPACE["host_from_canonical"])
    collection = bpy.data.collections.new("Reachin Independent Bilateral")
    objects, meshes = [], []

    def stage(name, mesh):
        meshes.append(mesh)
        obj = bpy.data.objects.new(name, mesh)
        objects.append(obj)
        collection.objects.link(obj)
        return obj

    try:
        backing = stage("Reachin Neutral Standard", _make_body(body, transform))
        backing[BODY_PROP] = BODY_ID
        for entry, lod, material, info, textures, scale in pieces:
            name = f"Reachin {entry['side']} · {entry['item_id']}"
            obj = stage(name, geometry.build_native_mesh(name, lod, transform))
            _, capabilities = materials.on_stocking_generated(
                obj, material, info, textures, True,
                bool(info["result_flags"] & abi.REACHIN_RESULT_NORMAL_DX), scale,
            )
            if textures["optics_v1"] is not None:
                _require(capabilities["optics_v1_input"] == "verified_abi_v1",
                         "Native material rejected the requested Optics V1 input")
            obj[ITEM_PROP] = json.dumps({
                "item_id": entry["item_id"],
                "design_id": entry["design_id"],
                "side": entry["side"],
                "material_slot_id": entry["material_slot"]["slot_id"],
                "item_digest_sha256": entry["item_digest_sha256"],
                "lod": 0,
            }, allow_nan=False)
        collection[COLLECTION_PROP] = json.dumps({
            "scope": "independent_bilateral_static_lod0",
            "backing": BODY_ID,
            "manifest": manifest,
        }, allow_nan=False)
        context.scene.collection.children.link(collection)
    except Exception:
        created_materials = {mat for mesh in meshes for mat in mesh.materials if mat}
        for obj in objects:
            bpy.data.objects.remove(obj, do_unlink=True)
        for mesh in meshes:
            bpy.data.meshes.remove(mesh)
        for mat in created_materials:
            materials.discard_unused_material(mat)
        bpy.data.collections.remove(collection, do_unlink=True)
        raise
    return collection
