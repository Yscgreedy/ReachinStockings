"""Realize a same-chart pose receipt without remapping retained dye."""
from __future__ import annotations

import hashlib
import json

from . import materials

DYE = "reachin_native_dyed_attachment"
PLACEMENT = "reachin_local_bind"
BASE = "BaseColor (sRGB, linear A)"
OPTICS = "Reachin Optics V1 (replaces alpha)"
FOOTPRINT = "OpticsV1 (linear RGB)"
POSE_ALPHA = "Pose Baked Alpha (linear A)"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def _sha(data):
    return hashlib.sha256(data).hexdigest()


def bound_identity(obj, recipe_json, side):
    """Seals the placement and retained dye receipt, not its external source files."""
    dye, placed = obj.get(DYE), obj.get(PLACEMENT)
    require(isinstance(dye, str) and isinstance(placed, str),
            "dyed pose optics requires a newly captured placed native attachment")
    receipt, placement = json.loads(dye), json.loads(placed)
    layers = receipt["dye_layers"]
    require(receipt["schema"] == "reachin-native-dyed-attachment.v1"
            and placement["schema"] == "reachin-blender-local-dyed-bind.v1"
            and layers["selected_side"] == side and layers["material_channel"] == "base_color_rgb_only"
            and layers["source_document_embedded"] is False
            and layers["source_resources_embedded"] is False
            and receipt["recipe"] == json.loads(recipe_json),
            "dyed pose optics requires the exact placed RGB-only dye receipt and recipe")
    return {"dye_attachment_sha256": _sha(dye.encode()), "placement_sha256": _sha(placed.encode())}


def supports(recipe):
    silhouette, export = recipe["silhouette"], recipe["export"]
    return (recipe["pose"]["mannequin"] == "cc0_female_standard"
            and silhouette["open_toe"] and silhouette["thigh_squish"] == 0
            and export["fit_basis"] == "target_neutral" and export["optics_v1"]
            and export.get("render_triangle_budget") is None and not export.get("display_scene"))


def _link(socket):
    require(len(socket.links) == 1 and not socket.links[0].is_muted,
            "dyed pose optics requires the original linked managed graph")
    return socket.links[0]


def _node(socket, output, kind, label):
    link = _link(socket)
    node = link.from_node
    require(link.from_socket.name == output and node.type == kind and node.label == label,
            f"dyed pose optics requires the original {label} route")
    return node


def _graph(mat):
    bsdf, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    base = _node(bsdf.inputs["Base Color"], "Color", "TEX_IMAGE", BASE)
    optics = _node(bsdf.inputs["Alpha"], "Opacity", "GROUP", OPTICS)
    uv_link = _link(optics.inputs["UV"])
    uv = uv_link.from_node
    alpha_link = _link(optics.inputs["Baked Alpha"])
    alpha = alpha_link.from_node
    footprint, = [n for n in optics.node_tree.nodes if n.type == "TEX_IMAGE" and n.label == FOOTPRINT]
    require(uv.type == "UVMAP" and uv.uv_map == "UVMap" and uv_link.from_socket.name == "UV"
            and _link(base.inputs["Vector"]).from_socket == uv.outputs["UV"]
            and alpha.type == "TEX_IMAGE" and alpha_link.from_socket.name == "Alpha"
            and (alpha == base or alpha.label == POSE_ALPHA)
            and _link(alpha.inputs["Vector"]).from_socket == uv.outputs["UV"],
            "dyed pose optics requires the original UVMap, dye and baked alpha routes")
    return base, optics, uv, alpha, footprint


def install(material, old, textures, dye, resources):
    """Edit only private copy-on-write state; call after checking the core receipt."""
    old_base, old_optics, _, _, old_footprint = _graph(old)
    base, optics, uv, alpha, _ = _graph(material)
    packed_base = base.image
    base_tex, optics_tex = textures["base_color"], textures["optics_v1"]
    size = (base_tex["width"], base_tex["height"])
    require(packed_base == old_base.image and packed_base.packed_file is not None
            and packed_base.colorspace_settings.name == "sRGB"
            and tuple(packed_base.size) == tuple(old_footprint.image.size) == size
            and size == (optics_tex["width"], optics_tex["height"])
            and tuple(dye["macro_grid"]) == size and base_tex["channels"] == 4
            and base_tex["color_space"] == 1
            and optics_tex["channels"] == 3 and optics_tex["color_space"] == 0,
            "dyed pose optics texture layout differs from the retained chart")
    packed_base_digest = _sha(packed_base.packed_file.data)
    posed_alpha = base_tex["bytes"][3::4]
    alpha_rgba = bytearray(4 * len(posed_alpha))
    alpha_rgba[3::4] = posed_alpha
    packed_alpha = materials._new_packed_image(
        resources, "Reachin pose baked alpha", *size,
        materials._u8_to_blender_rgba(dict(base_tex, bytes=alpha_rgba)), "Non-Color",
    )
    packed_optics = materials._new_packed_image(
        resources, "Reachin pose OpticsV1", *size,
        materials._u8_to_blender_rgba(optics_tex), "Non-Color",
    )
    group = old_optics.node_tree.copy()
    resources.append(group)
    group.use_fake_user = False
    group.nodes[old_footprint.name].image = packed_optics
    optics.node_tree = group

    tree = material.node_tree
    if alpha == base:
        alpha = tree.nodes.new("ShaderNodeTexImage")
        alpha.label = POSE_ALPHA
        alpha.location = (base.location.x, base.location.y - 190)
        alpha.extension = base.extension
        alpha.interpolation = base.interpolation
        tree.links.new(uv.outputs["UV"], alpha.inputs["Vector"])
        tree.links.new(alpha.outputs["Alpha"], optics.inputs["Baked Alpha"])
    alpha.image = packed_alpha
    final_base, final_optics, _, final_alpha, final_footprint = _graph(material)
    require(final_base.image == packed_base and final_alpha.image == packed_alpha
            and final_optics.node_tree == group and final_footprint.image == packed_optics
            and old_footprint.image != packed_optics
            and _sha(packed_base.packed_file.data) == packed_base_digest,
            "dyed pose optics failed to preserve the retained dye graph")
    return {
        "schema": "reachin-blender-dyed-pose-realization.v1",
        "retained_base_color_rgba8_sha256": dye["base_color_rgba8_sha256"],
        "retained_base_color_packed_sha256": packed_base_digest,
        "retained_dye_document_sha256": dye["document_sha256"],
        "posed_baked_alpha_u8_sha256": _sha(posed_alpha),
        "posed_optics_v1_rgb8_sha256": _sha(optics_tex["bytes"]),
        "non_optical_resources": "retained_attachment_unchanged",
    }
