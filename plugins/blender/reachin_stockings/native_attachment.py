"""Versioned, explicit native LOD0 attachment using the shared production core."""

from __future__ import annotations

import hashlib
import json
import math
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

from . import abi, geometry, materials
from .native_source import require, sample
from .recipe import compute_micro_normal_scale, parse_recipe_json

MANIFEST_SCHEMA = "reachin-blender-bind.v1"
LOCAL_MANIFEST_SCHEMA = "reachin-blender-local-bind.v1"
DYED_MANIFEST_SCHEMA = "reachin-blender-dyed-bind.v1"
LOCAL_DYED_MANIFEST_SCHEMA = "reachin-blender-local-dyed-bind.v1"
DYED_RECEIPT_SCHEMA = "reachin-native-dyed-attachment.v1"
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


def _read_manifest(filepath):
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
    return path, document


def _load_manifest(filepath, *, dyed, allow_local=False):
    path, document = _read_manifest(filepath)
    expected = {"schema", "semantic", "rig"}
    schema = DYED_MANIFEST_SCHEMA if dyed else MANIFEST_SCHEMA
    if dyed:
        expected |= {"wardrobe", "leg_overrides", "dye"}
    local_schema = LOCAL_DYED_MANIFEST_SCHEMA if dyed else LOCAL_MANIFEST_SCHEMA
    if allow_local and isinstance(document, dict) and document.get("schema") == local_schema:
        schema = local_schema
        expected.add("placement")
        require(isinstance(document.get("placement"), dict), "expected neutral placement")
    require(isinstance(document, dict) and set(document) == expected and document["schema"] == schema,
            "invalid binding manifest schema")
    semantic, manifest = document["semantic"], document["rig"]
    require(isinstance(semantic, dict) and isinstance(manifest, dict)
            and set(manifest) == {"rig_id", "rig_revision", "topology_sha256",
                                  "joint_sides", "vertex_sides"},
            "invalid declared semantic or rig fields")
    return path, document, semantic, manifest


def load_manifest(filepath):
    _, _, semantic, manifest = _load_manifest(filepath, dyed=False)
    return semantic, manifest


def load_dyed_manifest(filepath, knit_axis):
    path, document, semantic, manifest = _load_manifest(filepath, dyed=True)
    return semantic, manifest, _dyed_request(path, document, knit_axis)


def _dyed_request(path, document, knit_axis):
    dye = document["dye"]
    require(isinstance(dye, dict) and set(dye) == {"document", "document_sha256", "filter"}
            and dye["filter"] in ("center", "area"), "invalid retained dye declaration")
    name, digest = dye["document"], dye["document_sha256"]
    require(isinstance(name, str) and name.endswith(".json") and name not in (".json", "..json")
            and not any(c in name for c in "/\\:\0") and name != path.name,
            "expected a sibling retained layer JSON filename")
    require(isinstance(digest, str) and len(digest) == 64
            and all(c in "0123456789abcdef" for c in digest), "invalid retained dye SHA-256")
    require(isinstance(document["wardrobe"], dict) and isinstance(document["leg_overrides"], dict),
            "expected explicit wardrobe and leg overrides")
    return {
        "version": 1,
        "wardrobe": document["wardrobe"],
        "leg_overrides": document["leg_overrides"],
        "dye_layers_path": str(path.with_name(name)),
        "dye_layers_sha256": digest,
        "dye_filter": dye["filter"],
        "knit_axis": bool(knit_axis),
    }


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


def _sha(data):
    return hashlib.sha256(data).hexdigest()


def validate_dye_sources(dye, request):
    # Resolve only filenames derived from the bound document. Rust produces
    # coverage; the host never evaluates SVG or resolves its references.
    path = Path(request["dye_layers_path"])
    require(not path.is_symlink() and path.is_file(), "Expected a regular retained document")
    with path.open("rb") as f:
        raw = f.read((2 << 20) + 1)
    require(len(raw) <= 2 << 20 and _sha(raw) == request["dye_layers_sha256"],
            "Changed retained dye document")
    doc = json.loads(raw.decode(), object_pairs_hook=_unique_fields, parse_constant=_bad_constant)
    if not any(a["kind"] == "svg_mask" for a in doc["assets"]):
        return
    files = retained_resources(doc)
    records = dye["resources"]
    require(dye["mask_sampler"] == "png-mask-v1+rgb-luminance-v1+svg-mask-v1"
            and len(files) == len(records) and set(files) == {r["file"] for r in records},
            "Invalid retained SVG resource set")
    for record in records:
        name = record["file"]
        limit, digest = files[name]
        source = path.with_name(name)
        require(not source.is_symlink() and source.is_file(), "Expected a regular retained mask")
        with source.open("rb") as f:
            data = f.read(limit + 1)
        require(len(data) <= limit and _sha(data) == digest == record["sha256"],
                "Invalid retained mask SHA-256")
        if name.endswith(".svg"):
            coverage = record["coverage_u8_sha256"]
            require(record["rasterizer"] == "svg-mask-v1"
                    and record["encoding"] == "linear_coverage"
                    and record["coverage_grid"] == [64, 64]
                    and isinstance(coverage, str) and len(coverage) == 64
                    and all(c in "0123456789abcdef" for c in coverage), "Invalid SVG coverage receipt")


def retained_resources(doc):
    files = {}
    for asset in doc["assets"]:
        digest = asset["content_sha256"]
        require(isinstance(digest, str) and len(digest) == 64
                and all(c in "0123456789abcdef" for c in digest), "Invalid retained digest")
        if asset["kind"] == "svg_mask" and asset["encoding"] == "linear_coverage":
            files[f"svg-mask-v1-{digest}.svg"] = (64 << 10, digest)
        else:
            require(asset["kind"] == "png_mask", "Unsupported retained mask")
            files[f"png-mask-v1-{digest}.png"] = (4 << 20, digest)
    return files


def _validate_dyed_input(receipt, request, side, info, textures):
    dyed = receipt.get("dyed")
    require(isinstance(dyed, dict) and dyed.get("schema") == DYED_RECEIPT_SCHEMA
            and dyed.get("piece_id") == request["leg_overrides"].get("piece_id")
            and dyed.get("product") == request["leg_overrides"].get("product"),
            "inconsistent dyed native attachment identity")
    dye = dyed["dye_layers"]
    base = textures["base_color"]
    require(dye.get("document") == Path(request["dye_layers_path"]).name
            and dye.get("source_document_embedded") is False
            and dye.get("source_resources_embedded") is False,
            "invalid retained dye source provenance receipt")
    require(dye["selected_side"] == side
            and dye["document_sha256"] == request["dye_layers_sha256"]
            and dye["material_channel"] == "base_color_rgb_only"
            and (dye.get("dye_filter", {}).get("mode", "center") == request["dye_filter"])
            and base is not None and base["color_space"] == 1 and base["channels"] == 4
            and [base["width"], base["height"]] == dye["macro_grid"]
            and len(base["bytes"]) == base["width"] * base["height"] * 4
            and _sha(base["bytes"]) == dye["base_color_rgba8_sha256"],
            "invalid retained dye BaseColor resource receipt")
    validate_dye_sources(dye, request)
    recipe = parse_recipe_json(json.dumps(dyed["recipe"], allow_nan=False))
    axis_digest = dyed["micro_knit_axis_rgba8_sha256"]
    if request["knit_axis"]:
        axis = textures.get("micro_knit_axis")
        micro = textures.get("micro_detail_normal")
        require(micro is not None and micro["color_space"] == 0 and micro["channels"] == 4
                and len(micro["bytes"]) == micro["width"] * micro["height"] * 4
                and materials._valid_knit_axis(axis, micro)
                and axis_digest == _sha(axis["bytes"])
                and recipe["textile"]["weave_type"] in ("plain_sheer_nylon", "micro_rib"),
                "invalid dyed native knit-axis data")
    else:
        require(axis_digest is None, "unexpected opted-in knit axis")
    if recipe["export"].get("optics_v1"):
        require(info["result_flags"] & abi.REACHIN_RESULT_HAS_OPTICS_V1
                and textures["optics_v1"] is not None, "required native Optics V1 unavailable")
    return recipe


def _validate_dyed_graph(obj, request, recipe):
    mat, = obj.data.materials
    cap = json.loads(mat["reachin_optics_capabilities"])
    bsdf, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    def attached(socket, node_type, label):
        links = bsdf.inputs[socket].links
        return len(links) == 1 and links[0].from_node.type == node_type and links[0].from_node.label == label
    require(attached("Base Color", "TEX_IMAGE", "BaseColor (sRGB, linear A)"),
            "dyed BaseColor not linked to live material")
    base = bsdf.inputs["Base Color"].links[0].from_node
    require(base.image.packed_file is not None and len(base.inputs["Vector"].links) == 1
            and base.inputs["Vector"].links[0].from_node.type == "UVMAP"
            and base.inputs["Vector"].links[0].from_node.uv_map == "UVMap",
            "dyed BaseColor not packed on production UVMap")
    if request["knit_axis"]:
        axis, = [n for n in mat.node_tree.nodes if n.label == "Knit axis (Non-Color)"]
        micro, = [n for n in mat.node_tree.nodes if n.label == "MicroDetail_Normal (Non-Color)"]
        require(cap["tangent_mode"] == "micro_knit_axis" and axis.image.packed_file is not None
                and axis.image.colorspace_settings.is_data
                and len(axis.inputs["Vector"].links) == len(micro.inputs["Vector"].links) == 1
                and axis.inputs["Vector"].links[0].from_socket == micro.inputs["Vector"].links[0].from_socket
                and any(link.to_node.label == "Decode double angle" for link in axis.outputs["Color"].links)
                and attached("Tangent", "VECT_MATH", "Knit axis in world")
                and attached("Anisotropic", "MATH", "Knit anisotropy"),
                "requested native knit axis not realized")
    else:
        require(cap["tangent_mode"] == "uv_tangent_anisotropic", "unexpected native tangent mode")
    if recipe["export"].get("optics_v1"):
        require(cap["optics_mode"] == "optics_v1" and cap["optics_v1_input"] == "verified_abi_v1",
                "native Optics V1 could not be realized")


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


def attach(context, lib, recipe_json, filepath, side, *, knit_axis=False, dyed=False,
           session_path=None):
    """Create a separate posed output or leave the existing scene unchanged."""
    require(bpy.app.version[:2] == (5, 3), "native attachment requires Blender 5.3")
    require(side in ("left", "right"), "select Left or Right explicitly")
    body, arm = selected_pair(context)
    require(not any(obj.get(SOURCE_PROP) == body and obj.get("reachin_attachment_side") == side
                    for obj in context.scene.objects),
            "a native attachment already exists for this source and side")
    if dyed:
        require(recipe_json is None, "dyed native attachment uses its declared product recipe")
        if knit_axis:
            require(context.scene.render.engine == "CYCLES", "dyed native knit axis requires Cycles")
    session = None
    if session_path is not None:
        from . import body_session
        path, document = _read_manifest(filepath)
        semantic, manifest, session = body_session.resolve(context, path, document, session_path, dyed=dyed)
    else:
        path, document, semantic, manifest = _load_manifest(filepath, dyed=dyed, allow_local=True)
    placement = document.get("placement")
    if dyed:
        request = _dyed_request(path, document, knit_axis)
    context.view_layer.update()
    probe, _observed = sample(context, body, arm, semantic, manifest, placement=placement)
    if session is not None:
        body_session.check_surface(probe, session)
    probe["version"] = 1
    if dyed:
        generated = abi.generate_dyed_native_attachment(lib, request, probe, side)
    else:
        recipe = parse_recipe_json(recipe_json)
        generated = abi.generate_native_attachment(lib, recipe_json, probe, side)
    with generated as handle:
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
        if dyed:
            recipe = _validate_dyed_input(receipt, request, side, info, textures)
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
        if placement is not None:
            # Identity local basis and parent inverse. Inherit only the source
            # object's placement, never its mesh deformation a second time.
            obj.parent = body
            obj["reachin_local_bind"] = json.dumps(
                {"schema": document["schema"], "placement": placement}, allow_nan=False)
        _install_rig(obj, body, arm, lod0, binding["vertices"], side)
        materials.on_stocking_generated(
            obj, material_data, info, textures, True,
            bool(info["result_flags"] & abi.REACHIN_RESULT_NORMAL_DX), micro_scale,
        )
        if dyed:
            _validate_dyed_graph(obj, request, recipe)
            obj["reachin_native_dyed_attachment"] = json.dumps(receipt["dyed"], allow_nan=False)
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
        if session is not None:
            if dyed:
                session.update(
                    selected_side=side,
                    dyed_attachment_sha256=_sha(obj["reachin_native_dyed_attachment"].encode()),
                    native_attachment_sha256=_sha(obj[ATTACHMENT_PROP].encode()),
                )
            obj[body_session.PROPERTY] = json.dumps(session, allow_nan=False, separators=(",", ":"))
        # Capture opt-in provenance without making attachment depend on it.
        if recipe["export"].get("optics_v1") and (not dyed or placement is not None):
            from .pose_optics import capture_attachment
            source_recipe = json.dumps(receipt["dyed"]["recipe"], allow_nan=False) if dyed else recipe_json
            capture_attachment(obj, body, arm, source_recipe, dyed=dyed)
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
