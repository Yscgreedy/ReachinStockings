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
ORM = "ORM (Non-Color)"
POSE_ROUGHNESS = "Pose Roughness G (Non-Color)"
POSE_ROUGHNESS_CHANNEL = "Read pose roughness"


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


def roughness_enabled(receipt):
    return (receipt is not None and
            "posed_roughness" in receipt["blender_dyed_realization"])


def _roughness_graph(material, uv, enabled):
    bsdf, = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    metallic = _link(bsdf.inputs["Metallic"])
    separator = metallic.from_node
    require(separator.type == "SEPARATE_COLOR" and separator.mode == "RGB"
            and metallic.from_socket == separator.outputs["Blue"],
            "pose roughness requires the original ORM metalness route")
    orm = _node(separator.inputs["Color"], "Color", "TEX_IMAGE", ORM)
    require(orm.image is not None and orm.image.packed_file is not None
            and orm.image.colorspace_settings.name == "Non-Color"
            and _link(orm.inputs["Vector"]).from_socket == uv.outputs["UV"],
            "pose roughness requires the original packed linear ORM on UVMap")
    rough = _link(bsdf.inputs["Roughness"])
    images = [n for n in material.node_tree.nodes if n.label == POSE_ROUGHNESS]
    channels = [n for n in material.node_tree.nodes if n.label == POSE_ROUGHNESS_CHANNEL]
    if not enabled:
        require(not images and not channels and rough.from_socket == separator.outputs["Green"],
                "pose roughness requires the original ORM.G route")
        return bsdf, separator, orm, None, None
    require(len(images) == len(channels) == 1, "missing or duplicate pose roughness route")
    image, channel = images[0], channels[0]
    require(image.type == "TEX_IMAGE" and channel.type == "SEPARATE_COLOR"
            and channel.mode == "RGB" and rough.from_socket == channel.outputs["Red"]
            and _link(channel.inputs["Color"]).from_socket == image.outputs["Color"]
            and _link(image.inputs["Vector"]).from_socket == uv.outputs["UV"]
            and all(len(s.links) == (1 if s.name == "Color" else 0) for s in image.outputs)
            and all(len(s.links) == (1 if s.name == "Red" else 0) for s in channel.outputs),
            "pose roughness route is no longer the isolated generated input")
    return bsdf, separator, orm, image, channel


def install_roughness(material, texture, was_enabled, enabled, resources):
    """Change only a private material copy's specular roughness input."""
    if not (was_enabled or enabled):
        return None
    _, _, uv, _, _ = _graph(material)
    bsdf, separator, orm, image, channel = _roughness_graph(material, uv, was_enabled)
    tree = material.node_tree
    if not enabled:
        tree.links.new(separator.outputs["Green"], bsdf.inputs["Roughness"])
        tree.nodes.remove(channel)
        tree.nodes.remove(image)
        _roughness_graph(material, uv, False)
        return None
    size = tuple(orm.image.size)
    require(texture["channels"] == 4 and texture["color_space"] == 0
            and (texture["width"], texture["height"]) == size
            and len(texture["bytes"]) == 4 * size[0] * size[1],
            "pose roughness texture layout differs from retained ORM")
    packed_orm = _sha(orm.image.packed_file.data)
    g = texture["bytes"][1::4]
    rgba = bytearray([255]) * (4 * len(g))
    rgba[0::4] = rgba[1::4] = rgba[2::4] = g
    posed = materials._new_packed_image(
        resources, "Reachin pose roughness", *size,
        materials._u8_to_blender_rgba(dict(texture, bytes=rgba)), "Non-Color",
    )
    if not was_enabled:
        image = tree.nodes.new("ShaderNodeTexImage")
        image.label = POSE_ROUGHNESS
        image.location = (orm.location.x, orm.location.y - 190)
        image.extension = orm.extension
        image.interpolation = orm.interpolation
        channel = tree.nodes.new("ShaderNodeSeparateColor")
        channel.label = POSE_ROUGHNESS_CHANNEL
        channel.mode = "RGB"
        channel.location = (separator.location.x, separator.location.y - 190)
        tree.links.new(uv.outputs["UV"], image.inputs["Vector"])
        tree.links.new(image.outputs["Color"], channel.inputs["Color"])
        tree.links.new(channel.outputs["Red"], bsdf.inputs["Roughness"])
    image.image = posed
    _, _, retained_orm, active, _ = _roughness_graph(material, uv, True)
    require(retained_orm == orm and _sha(retained_orm.image.packed_file.data) == packed_orm
            and active.image == posed, "pose roughness did not preserve the original ORM")
    return {
        "schema": "reachin-blender-dyed-pose-roughness.v1",
        "source_orm_rgba8_sha256": _sha(texture["bytes"]),
        "applied_g_u8_sha256": _sha(g),
        "retained_orm_packed_sha256": packed_orm,
    }
