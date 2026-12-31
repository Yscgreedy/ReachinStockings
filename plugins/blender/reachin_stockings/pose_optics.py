"""Explicit material refresh for a verified same-side native pose snapshot.

No mesh, shape key, rig, body, selection, or user-provided file is modified.
The existing production baker uses the evaluated garment metric once. This
is not a live animated material, physical solver, or arbitrary chart rebind.
"""
from __future__ import annotations

from array import array
import hashlib
import json
import math
import struct
import sys

import bpy

from . import abi, dyed_pose_optics, materials
from .recipe import compute_micro_normal_scale, parse_recipe_json

PROVENANCE = "reachin_native_pose_optics_source"
RECEIPT = "reachin_native_pose_optics"
SCHEMA = "reachin-blender-pose-optics-source.v1"
DYED_SCHEMA = "reachin-blender-dyed-pose-optics-source.v1"
RECEIPT_SCHEMA = "reachin-native-pose-optics.v1"
MAX_VERTICES = 100_000
MAX_CORNERS = 600_000


def require(condition, message):
    if not condition:
        raise ValueError(message)


def _sha(data):
    return hashlib.sha256(data).hexdigest()


def _json(value):
    return json.dumps(value, allow_nan=False, sort_keys=True, separators=(",", ":"))


def _canonical(point):
    # Exact inverse of the original native attachment signed axis permutation.
    return [float(point.x), float(point.z), -float(point.y)]


def _coordinates(mesh):
    require(0 < len(mesh.vertices) <= MAX_VERTICES
            and 0 < len(mesh.loops) <= MAX_CORNERS
            and len(mesh.uv_layers) == 1 and mesh.uv_layers.active.name == "UVMap"
            and all(len(p.vertices) == 3 for p in mesh.polygons)
            and len(mesh.loops) == len(mesh.polygons) * 3,
            "unsupported pose optics mesh / UV topology")
    positions = [_canonical(v.co) for v in mesh.vertices]
    uvs = [None] * len(positions)
    indices = []
    uv = mesh.uv_layers.active.uv
    for face in mesh.polygons:
        for li in face.loop_indices:
            i = mesh.loops[li].vertex_index
            val = list(uv[li].vector)
            require(uvs[i] is None or uvs[i] == val, "pose optics split corner UV disagreement")
            uvs[i] = val
            indices.append(i)
    require(all(v is not None for v in uvs)
            and all(math.isfinite(x) for v in positions + uvs for x in v),
            "pose optics requires finite referenced vertices and UVs")
    return positions, indices, uvs


def _chart_digest(positions, indices, uvs):
    h = hashlib.sha256(b"reachin-native-pose-chart-v1\0")
    h.update(struct.pack("<QQ", len(positions), len(indices)))
    for p in positions:
        h.update(struct.pack("<3f", *p))
    for i in indices:
        h.update(struct.pack("<I", i))
    for t in uvs:
        h.update(struct.pack("<2f", *t))
    return h.hexdigest()


def _pose_digest(positions):
    h = hashlib.sha256()
    for p in positions:
        h.update(struct.pack("<3f", *p))
    return h.hexdigest()


def _value(v):
    if v is None or isinstance(v, (int, float, bool, str)):
        return v
    if isinstance(v, set):
        return sorted(v)
    return list(v)


def _no_animation(datablock):
    require(getattr(datablock, "animation_data", None) is None,
            "pose optics refuses animated managed materials, nodes or images")


def _rna_values(item, ignored=frozenset()):
    """Read nested owned RNA settings, including readonly container pointers.

    Data-block references are identities, not recursive access to unrelated
    objects or assets. Node graphs/images are separately read by their actual
    ownership paths. Pixels, sockets and link collections have explicit hashes.
    """
    skipped = {"rna_type", "id_data", "parent", "nodes", "links", "inputs", "outputs",
               "internal_links", "pixels", "animation_data", "node_tree", "image", "use_fake_user",
               "use_extra_user", "interface"}
    def walk(value, depth, seen):
        require(depth <= 8, "pose optics unsupported nested material settings")
        # Embedded Blender RNA structs (e.g. ColorMapping and ColorRamp)
        # can share an address; only the same typed address is a cycle.
        ident = (value.bl_rna.identifier, value.as_pointer())
        if ident in seen:
            return {"cycle": value.bl_rna.identifier}
        seen = seen | {ident}
        result = {}
        for p in value.bl_rna.properties:
            key = p.identifier
            if key in skipped or (depth == 0 and key in ignored):
                continue
            if p.type in {"BOOLEAN", "INT", "FLOAT", "STRING", "ENUM"} and not p.is_readonly:
                result[key] = _value(getattr(value, key))
            elif p.type in {"POINTER", "COLLECTION"}:
                data = getattr(value, key)
                if data is None:
                    result[key] = None
                    continue
                def nested(v):
                    if isinstance(v, bpy.types.ID):
                        return [v.bl_rna.identifier, v.name_full,
                                v.library.filepath if v.library else None]
                    require(hasattr(v, "bl_rna") and hasattr(v, "as_pointer"),
                            "pose optics unsupported nested material property")
                    return walk(v, depth + 1, seen)
                if p.type == "COLLECTION":
                    require(len(data) <= 4096, "pose optics oversized nested material settings")
                    result[key] = [nested(v) for v in data]
                else:
                    result[key] = nested(data)
        return result
    return walk(item, 0, set())


def _idprops(datablock):
    def value(v):
        if v is None or isinstance(v, (int, float, bool, str)):
            return v
        if hasattr(v, "to_dict"):
            return {k: value(x) for k, x in v.to_dict().items()}
        if isinstance(v, dict):
            return {k: value(x) for k, x in v.items()}
        if hasattr(v, "to_list"):
            return list(v.to_list())
        if isinstance(v, (list, tuple)):
            return [value(x) for x in v]
        raise ValueError("unsupported artist-authored managed ID property")
    return {k: value(v) for k, v in datablock.items()}


def _image_signature(image):
    require(image is not None and image.packed_file is not None and image.library is None,
            "pose optics requires local packed generated images")
    _no_animation(image)
    w, h = image.size
    require(0 < w <= 1024 and 0 < h <= 1024, "unsupported packed pose optics image size")
    pixels = array("f", [0]) * (w * h * 4)
    image.pixels.foreach_get(pixels)
    return [image.name, w, h, image.colorspace_settings.name, image.alpha_mode,
            _rna_values(image), _idprops(image),
            _sha(pixels.tobytes()), _sha(image.packed_file.data)]


def _material_digest(mat):
    require(mat is not None and mat.library is None and mat.get("reachin_managed")
            and mat.use_nodes and mat.node_tree is not None, "expected original Reachin-managed node material")
    _no_animation(mat)
    # Include artist-affecting writable Material RNA (including displacement
    # method), all node inputs/outputs and links, packed image settings and
    # contents. Changing UI layout alone is not a material edit.
    ignored = {"select", "location", "location_absolute", "width", "height", "dimensions",
               "show_options", "show_preview", "show_texture", "hide", "use_custom_color", "color"}
    trees = {}
    def graph(tree):
        if tree.name in trees:
            return
        require(tree.library is None, "pose optics refuses linked managed node groups")
        _no_animation(tree)
        trees[tree.name] = None
        nodes = []
        for n in sorted(tree.nodes, key=lambda node: node.name):
            data = [n.name, n.bl_idname, _rna_values(n, ignored), _idprops(n)]
            for sockets in (n.inputs, n.outputs):
                data.append([(s.identifier, s.bl_idname, _value(s.default_value)
                              if hasattr(s, "default_value") else None) for s in sockets])
            if n.type == "TEX_IMAGE":
                data.append(_image_signature(n.image))
                data.append(_rna_values(n.image_user))
            if n.type == "GROUP":
                require(n.node_tree is not None, "missing managed node group")
                data.append(n.node_tree.name)
                graph(n.node_tree)
            nodes.append(data)
        links = sorted((l.from_node.name, l.from_socket.identifier,
                        l.to_node.name, l.to_socket.identifier,
                        bool(l.is_muted), l.multi_input_sort_id) for l in tree.links)
        interface = [_rna_values(i) for i in tree.interface.items_tree]
        trees[tree.name] = [nodes, links, interface, _idprops(tree)]
    graph(mat.node_tree)
    return _sha(_json([mat.node_tree.name, _rna_values(mat), trees, _idprops(mat)]).encode())


def _effective_material(obj):
    require(len(obj.data.materials) == len(obj.material_slots) == 1
            and obj.material_slots[0].link == "DATA"
            and obj.material_slots[0].material == obj.data.materials[0]
            and all(p.material_index == 0 for p in obj.data.polygons),
            "pose optics refuses object-linked or overridden material slots")
    return obj.data.materials[0]


def _binding_digest(obj, source, arm):
    """Reject edited bind mesh, influence rows, relative targets, drivers or rig rest basis."""
    def mesh_data(o):
        require(not o.show_only_shape_key, "pose optics refuses show-only shape key overrides")
        m = o.data
        groups = [g.name for g in o.vertex_groups]
        rows = [[list(v.co), [(g.group, g.weight) for g in v.groups]] for v in m.vertices]
        triangles = [list(f.vertices) for f in m.polygons]
        keys = m.shape_keys
        shapes = []
        if keys:
            require(keys.use_relative, "pose optics requires relative shape keys")
            shapes = [[k.name, k.relative_key.name, k.mute, k.vertex_group,
                       k.slider_min, k.slider_max, k.interpolation, [list(v.co) for v in k.data]]
                      for k in keys.key_blocks]
        return [o.name, groups, rows, triangles, shapes]

    # Source key values/animation and armature pose are legitimate pose inputs.
    # The *generated* garment's driver plumbing is not an authoring input.
    keys, source_keys = obj.data.shape_keys, source.data.shape_keys
    drivers = []
    if source_keys is not None:
        require(keys is not None and [k.name for k in keys.key_blocks] ==
                [k.name for k in source_keys.key_blocks], "pose optics shape binding changed")
        anim = keys.animation_data
        targets = list(keys.key_blocks)[1:]
        require((not targets and anim is None) or
                (anim is not None and anim.action is None and not len(anim.nla_tracks)
                 and len(anim.drivers) == len(targets)), "pose optics generated shape driver stack changed")
        for key in targets:
            fc = anim.drivers.find(key.path_from_id("value"))
            require(fc is not None and not fc.mute and not len(fc.modifiers)
                    and fc.extrapolation == "LINEAR" and len(fc.keyframe_points) == 2
                    and [tuple(k.co) for k in fc.keyframe_points] == [(0.,0.),(1.,1.)]
                    and fc.driver.type == "AVERAGE" and not fc.driver.use_self
                    and len(fc.driver.variables) == 1, "pose optics generated shape driver changed")
            var = fc.driver.variables[0]
            require(var.type == "SINGLE_PROP" and len(var.targets) == 1
                    and var.targets[0].id == source_keys
                    and var.targets[0].data_path == source_keys.key_blocks[key.name].path_from_id("value"),
                    "pose optics generated shape driver target changed")
            curve = [[list(k.co), list(k.handle_left), list(k.handle_right), k.handle_left_type,
                      k.handle_right_type, k.interpolation, k.easing, k.amplitude, k.back, k.period]
                     for k in fc.keyframe_points]
            drivers.append([fc.data_path, fc.array_index, fc.extrapolation, fc.auto_smoothing,
                            var.name, var.targets[0].data_path, curve])
    else:
        require(keys is None, "pose optics refuses introduced garment shape keys")
    bones = [[b.name, b.parent.name if b.parent else None, b.get("rs_id"), b.use_deform,
              [list(r) for r in b.matrix_local]] for b in arm.data.bones]
    source_ids = {k: source.data.get("rs_" + k) for k in
                  ("mesh_id", "mesh_revision", "neutral_pose_id", "neutral_pose_revision", "semantic_revision")}
    arm_ids = {k: arm.data.get("rs_" + k) for k in
               ("rig_id", "rig_revision", "neutral_pose_id", "neutral_pose_revision")}
    return _sha(_json([mesh_data(obj), mesh_data(source), arm.name, bones,
                       source_ids, arm_ids, drivers]).encode())

def capture_attachment(obj, source, arm, recipe_json, *, dyed=False):
    """Additive provenance, never a dependency of the legacy attachment."""
    try:
        recipe = parse_recipe_json(recipe_json)
        if recipe["textile"]["weave_type"] not in ("plain_sheer_nylon", "micro_rib"):
            return
        positions, indices, uvs = _coordinates(obj.data)
        mat = _effective_material(obj)
        meta = obj["reachin_native_attachment"]
        provenance = {
            "schema": DYED_SCHEMA if dyed else SCHEMA,
            "recipe": recipe_json, "recipe_sha256": _sha(recipe_json.encode()),
            "attachment_sha256": _sha(meta.encode()),
            "chart_sha256": _chart_digest(positions, indices, uvs),
            "material_sha256": _material_digest(mat),
            "binding_sha256": _binding_digest(obj, source, arm),
        }
        if dyed:
            require(dyed_pose_optics.supports(recipe), "unsupported placed dyed pose optics recipe")
            provenance["dyed_binding"] = dyed_pose_optics.bound_identity(
                obj, recipe_json, json.loads(meta)["side"])
        obj[PROVENANCE] = _json(provenance)
    except Exception as exc:
        # Preserve old output. This explicit option refuses missing provenance
        # and retains its own diagnostic rather than guessing the source.
        obj[PROVENANCE + "_error"] = str(exc)


def _validated(context, obj):
    # The canonical sampler is packaged in the installed ZIP. Source-only
    # material tests must not require the optional native attachment module.
    from .native_source import rigid, topology
    require(obj == context.active_object and tuple(context.selected_objects) == (obj,),
            "select exactly one native single-side stocking")
    require("reachin_stockings_meta" not in obj,
            "pose optics does not accept static/full-pair selected-body meshes with potentially shared UV charts")
    require(context.mode == "OBJECT" and context.scene.unit_settings.scale_length == 1
            and obj.type == "MESH" and obj.library is None and obj.data.library is None
            and obj.data.users == 1 and len(obj.users_scene) == 1
            and PROVENANCE in obj,
            "pose optics requires a local native single-side attachment with captured provenance: "
            + str(obj.get(PROVENANCE + "_error", "")))
    meta = json.loads(obj["reachin_native_attachment"])
    provenance = json.loads(obj[PROVENANCE])
    require(meta["schema"] == "reachin-native-attachment.v1" and meta["lod"] == 0
            and meta["side"] in ("left", "right") and obj["reachin_attachment_side"] == meta["side"]
            and provenance["schema"] in (SCHEMA, DYED_SCHEMA)
            and meta["shape_order"] == "relative_shape_keys_then_linear_armature"
            and provenance["attachment_sha256"] == _sha(obj["reachin_native_attachment"].encode())
            and provenance["recipe_sha256"] == _sha(provenance["recipe"].encode()),
            "stale pose optics attachment / recipe provenance")
    body = obj.get("reachin_native_attachment_source")
    require(body is not None and body.type == "MESH" and body.library is None
            and context.view_layer.objects.get(body.name) == body and len(obj.modifiers) == 1
            and len(body.modifiers) == 1, "missing native source or unsupported modifier stack")
    dyed = provenance["schema"] == DYED_SCHEMA
    require(dyed == (dyed_pose_optics.DYE in obj) == ("dyed_binding" in provenance),
            "dyed pose optics requires an unedited captured dye provenance")
    if dyed:
        require(provenance.get("dyed_binding") == dyed_pose_optics.bound_identity(
                    obj, provenance["recipe"], meta["side"])
                and obj.parent == body and obj.parent_type == "OBJECT"
                and obj.matrix_parent_inverse.is_identity and obj.matrix_basis.is_identity
                and not obj.constraints,
                "dyed pose optics retained dye or placement binding has changed")
    mod = obj.modifiers[0]
    arm = mod.object
    require(arm is not None and arm.type == "ARMATURE" and arm.library is None
            and context.view_layer.objects.get(arm.name) == arm and arm.data.pose_position == "POSE"
            and body.modifiers[0].object == arm
            and arm.data.get("rs_rig_id") == meta["rig_id"]
            and arm.data.get("rs_rig_revision") == meta["rig_revision"]
            and body.data.get("rs_semantic_revision") == meta["semantic_revision"]
            and all(arm.data.get("rs_" + k) == body.data.get("rs_" + k)
                    for k in ("neutral_pose_id", "neutral_pose_revision"))
            and topology(body.data)[1] == meta["source_topology_sha256"],
            "stale native source rig or topology")
    for m in (mod, body.modifiers[0]):
        require(m.type == "ARMATURE" and m.object == arm and m.show_viewport and m.show_render
                and m.use_vertex_groups and not (m.use_bone_envelopes or m.use_deform_preserve_volume
                or m.use_multi_modifier or m.vertex_group), "unsupported native pose modifier")
    rigid(obj.matrix_world)
    rigid(body.matrix_world)
    rigid(arm.matrix_world)
    require(_binding_digest(obj, body, arm) == provenance["binding_sha256"],
            "pose optics binding has changed since native attachment")
    mat = _effective_material(obj)
    require(_material_digest(mat) == provenance["material_sha256"],
            "pose optics refuses an edited or replaced managed material")
    cap = json.loads(mat["reachin_optics_capabilities"])
    require(cap["optics_mode"] == "optics_v1" and cap["tangent_mode"] in
            ("uv_tangent_anisotropic", "micro_knit_axis")
            and context.scene.render.engine == "CYCLES", "pose optics requires active Cycles Optics V1")
    neutral, indices, uvs = _coordinates(obj.data)
    require(len(neutral) == meta["vertices"] and len(indices) == meta["triangles"] * 3
            and _chart_digest(neutral, indices, uvs) == provenance["chart_sha256"],
            "pose optics neutral chart differs from the original attachment")
    context.view_layer.update()
    evaluated = obj.evaluated_get(context.evaluated_depsgraph_get())
    rigid(evaluated.matrix_world)
    require(len(evaluated.modifiers) == 1 and evaluated.modifiers[0].type == "ARMATURE",
            "unsupported evaluated modifier stack")
    posed, posed_indices, posed_uv = _coordinates(evaluated.data)
    require(posed_indices == indices and posed_uv == uvs and len(posed) == len(neutral),
            "pose optics evaluated topology or corner UV order changed")
    return (meta, provenance, mat, cap["tangent_mode"] == "micro_knit_axis",
            {"version": 1, "neutral_positions": neutral, "posed_positions": posed,
             "indices": indices, "uvs": uvs})


def _validate_receipt(receipt, snapshot, side, info, textures):
    require(receipt.get("schema") == RECEIPT_SCHEMA and receipt.get("side") == side
            and receipt.get("lod") == 0 and info["lod_count"] == 1
            and receipt["source_chart_sha256"] == _chart_digest(
                snapshot["neutral_positions"], snapshot["indices"], snapshot["uvs"])
            and receipt["pose_positions_sha256"] == _pose_digest(snapshot["posed_positions"])
            and receipt["vertices"] == len(snapshot["neutral_positions"])
            and receipt["triangles"] * 3 == len(snapshot["indices"])
            and receipt["macro_resolution"] == info["texture_resolution"]
            and receipt["metrics"]["covered_texels"] > 0
            and receipt["metrics"]["covered_texels"] + receipt["metrics"]["uncovered_texels"]
                == info["texture_resolution"] ** 2,
            "inconsistent pose optics receipt")
    for name in ("base_color", "normal", "orm", "micro_detail_normal", "optics_v1", "micro_knit_axis"):
        if name == "micro_knit_axis" and name not in textures:
            continue
        tex = textures[name]
        declared = receipt["textures"]["optics_v1_rgb8" if name == "optics_v1" else name]
        require(tex is not None and declared["size"] == [tex["width"], tex["height"]]
                and declared["sha256"] == _sha(tex["bytes"]), "pose optics texture receipt mismatch")
    displacement = textures["displacement_u16"]
    packed = array("H", displacement["values"])
    if sys.byteorder != "little":
        packed.byteswap()
    declared = receipt["textures"]["displacement_u16_le"]
    require(declared["size"] == [displacement["width"], displacement["height"]]
            and declared["sha256"] == _sha(packed.tobytes()), "pose optics displacement receipt mismatch")


def refresh(context, lib, obj, *, refresh_roughness=False):
    from .native_attachment import _material_inputs
    meta, provenance, old, axis, snapshot = _validated(context, obj)
    dyed = provenance["schema"] == DYED_SCHEMA
    require(not refresh_roughness or dyed, "pose roughness opt-in requires a certified placed dyed attachment")
    was_roughness = False
    reuse_optics = False
    current_pose = _pose_digest(snapshot["posed_positions"])
    prior_receipt = obj.get(RECEIPT)
    if prior_receipt is not None:
        previous = json.loads(prior_receipt)
        require(provenance.get("receipt_sha256") == _sha(prior_receipt.encode())
                and previous["schema"] == RECEIPT_SCHEMA
                and previous["side"] == meta["side"]
                and previous["source_chart_sha256"] == provenance["chart_sha256"]
                and previous["pose_positions_sha256"] == provenance.get("last_pose_sha256"),
                "pose optics previous snapshot receipt was edited")
        if dyed:
            was_roughness = dyed_pose_optics.roughness_enabled(previous)
        if current_pose == previous["pose_positions_sha256"]:
            if was_roughness == refresh_roughness:
                return previous
            reuse_optics = True
    else:
        require("receipt_sha256" not in provenance and "last_pose_sha256" not in provenance,
                "pose optics previous snapshot receipt is missing")
    recipe = parse_recipe_json(provenance["recipe"])
    with abi.generate_native_pose_optics(lib, provenance["recipe"], snapshot, meta["side"]) as handle:
        receipt, info, lod = handle.native_attachment_receipt(), handle.info(), handle.lod0_mesh()
        require(lod["has_tangents"] and lod["topology_matches"] and lod["indices"] == snapshot["indices"]
                and list(map(list, lod["positions"])) == snapshot["neutral_positions"]
                and list(map(list, lod["uvs"])) == snapshot["uvs"],
                "pose optics returned unexpected neutral geometry")
        tex = _material_inputs(handle, axis)
        _validate_receipt(receipt, snapshot, meta["side"], info, tex)
        mat_data = handle.material()
    # Prepare the new generated graph on a disposable, unlinked object
    # (no mesh swap, no custom material edits, no geometry/rig writes).
    mesh = stage = created = None
    staged_resources = []
    old_source, old_receipt = obj[PROVENANCE], obj.get(RECEIPT)
    old_name = obj.reachin_stockings.material_name
    old_fake_user = old.use_fake_user
    committed = False
    try:
        mesh = bpy.data.meshes.new("Reachin pose optics staging")
        stage = bpy.data.objects.new("Reachin pose optics staging", mesh)
        if dyed:
            created = old.copy()
            created.use_fake_user = False
            mesh.materials.append(created)
            if reuse_optics:
                prior_core = {k: v for k, v in previous.items() if k != "blender_dyed_realization"}
                require(prior_core == receipt, "pose roughness same-pose core bake changed")
                realization = dict(previous["blender_dyed_realization"])
                realization.pop("posed_roughness", None)
            else:
                realization = dyed_pose_optics.install(
                    created, old, tex, json.loads(obj[dyed_pose_optics.DYE])["dye_layers"], staged_resources)
            receipt["blender_dyed_realization"] = realization
            roughness = dyed_pose_optics.install_roughness(
                created, tex["orm"], was_roughness, refresh_roughness, staged_resources)
            if roughness is not None:
                receipt["blender_dyed_realization"]["posed_roughness"] = roughness
        else:
            materials.on_stocking_generated(
                stage, mat_data, info, tex, True,
                bool(info["result_flags"] & abi.REACHIN_RESULT_NORMAL_DX),
                compute_micro_normal_scale(recipe, info["texture_resolution"],
                                          has_reference=bool(info["result_flags"] & abi.REACHIN_RESULT_HAS_REFERENCE)))
            created, = stage.data.materials
        cap = json.loads(created["reachin_optics_capabilities"])
        require(cap["optics_mode"] == "optics_v1" and cap["tangent_mode"] ==
                ("micro_knit_axis" if axis else "uv_tangent_anisotropic"),
                "pose optics material graph did not realize requested inputs")
        created.name = f"Reachin {meta['side']} pose optics {current_pose[:8]}"
        provenance["material_sha256"] = _material_digest(created)
        receipt_json = _json(receipt)
        provenance["receipt_sha256"] = _sha(receipt_json.encode())
        provenance["last_pose_sha256"] = current_pose
        provenance["previous_material"] = old.name
        # Explicit copy-on-write delivery. Never discard the previous artist
        # datablock, its graph, options or image/group references.
        old.use_fake_user = True
        obj.data.materials[0] = created
        require(_effective_material(obj) == created, "pose optics failed to assign the effective data material slot")
        obj.reachin_stockings.material_name = created.name
        obj[PROVENANCE] = _json(provenance)
        obj[RECEIPT] = receipt_json
        committed = True
    finally:
        if not committed:
            obj.data.materials[0] = old
            old.use_fake_user = old_fake_user
            obj.reachin_stockings.material_name = old_name
            obj[PROVENANCE] = old_source
            if old_receipt is None:
                if RECEIPT in obj: del obj[RECEIPT]
            else:
                obj[RECEIPT] = old_receipt
        attached = list(mesh.materials) if mesh is not None else []
        if stage is not None:
            bpy.data.objects.remove(stage, do_unlink=True)
        if mesh is not None:
            bpy.data.meshes.remove(mesh)
        if not committed:
            if dyed and created is not None:
                materials.discard_unused_material(created, staged_resources)
            else:
                for candidate in attached:
                    if candidate is not None:
                        materials.discard_unused_material(candidate)
    return receipt


class REACHIN_OT_refresh_pose_optics(bpy.types.Operator):
    bl_idname = "reachin.refresh_pose_optics"
    bl_label = "Generate pose material copy (keep prior)"
    bl_description = "Assign a fresh generated pose material and keep the previous material saved; static snapshot, no live animation or contact solve"
    bl_options = {"REGISTER", "UNDO"}

    __annotations__ = {
        "refresh_roughness": bpy.props.BoolProperty(
            name="Refresh posed roughness",
            description="Also use the pose baker's ORM.G for a certified placed dyed attachment",
            default=False,
        ),
    }

    @classmethod
    def poll(cls, context):
        obj = context.active_object
        return obj is not None and context.mode == "OBJECT" and len(context.selected_objects) == 1 and obj.type == "MESH"

    def execute(self, context):
        try:
            pref = context.preferences.addons["reachin_stockings"].preferences
            lib, _, _ = abi.load_library(pref.library_path)
            obj = context.active_object
            old = obj.active_material
            receipt = refresh(context, lib, obj, refresh_roughness=self.refresh_roughness)
            if obj.active_material == old:
                self.report({"INFO"}, "Existing generated pose material already matches this snapshot")
            else:
                mode = " + roughness" if self.refresh_roughness else ""
                self.report({"INFO"}, f"Pose material copy{mode}: {receipt['changed_texels']['optics_v1']} optical texels vs neutral; prior material retained")
            return {"FINISHED"}
        except Exception as exc:
            self.report({"ERROR"}, f"Reachin pose optics refused: {exc}")
            return {"CANCELLED"}


class VIEW3D_PT_reachin_pose_optics(bpy.types.Panel):
    bl_label = "Native pose optics snapshot"
    bl_parent_id = "VIEW3D_PT_reachin_stockings"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Reachin"
    bl_options = {"DEFAULT_CLOSED"}

    def draw(self, context):
        obj = context.active_object
        self.layout.label(text="Single-side native Standard · Cycles")
        self.layout.label(text="New generated material; prior kept saved")
        self.layout.label(text="Static snapshot; refresh after changing pose")
        row = self.layout.row()
        row.enabled = obj is not None and PROVENANCE in obj
        has_dye = row.enabled and dyed_pose_optics.DYE in obj
        row.operator("reachin.refresh_pose_optics",
                     text="Refresh optics only (neutral roughness)" if has_dye else
                     REACHIN_OT_refresh_pose_optics.bl_label,
                     icon="MATERIAL").refresh_roughness = False
        if has_dye:
            self.layout.operator("reachin.refresh_pose_optics", text="Refresh optics + roughness",
                                 icon="MATERIAL").refresh_roughness = True
        if obj is not None and RECEIPT in obj:
            self.layout.label(text="Material is a previously baked pose; not live")


CLASSES = (REACHIN_OT_refresh_pose_optics, VIEW3D_PT_reachin_pose_optics)
