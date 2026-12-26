"""Native Blender 5.3+ optical material builder for ReachinStockings (#66).

Rebuilds OpenPBR 1.0 Principled BSDF, editable Optics V1 angular occlusion,
and shortest-arc Layered Normals directly from in-memory C ABI textures and
parameters—without Studio, intermediate GLB, or external texture files.
"""

from __future__ import annotations

import json
import math
from array import array
from typing import Any

import bpy

from .color_space import (
    CORE_RGB_SPACE, core_rgba_to_scene_linear, check_texture_colorspace,
    set_texture_colorspace, working_space_id,
)
from .engine_capabilities import engine_capability_receipt, require_principled_contract

UNSUPPORTED_OR_APPROXIMATED = [
    "cylindrical_filament_lobe",
    "coat_darkening",
    "coat_roughness_anisotropy",
    "openpbr_inputs_without_native_socket",
    "true_mesh_displacement",
    "studio_strip_softbox_and_tension_luster",
    "kubelka_munk_inter_reflection_and_micro_glint",
]

OPTICS_GROUP_NAME = "Reachin Optics V1"
LAYERED_NORMALS_GROUP_NAME = "Reachin Layered Normals"


_MANAGED = "reachin_managed"
_RESOURCE = "reachin_blender_owned_resource"
_OPTICS_V1_FLAG = 1 << 0  # REACHIN_RESULT_HAS_OPTICS_V1, current ABI 1.x


def _new_packed_image(
    resources: list,
    name: str,
    width: int,
    height: int,
    pixels: array,
    colorspace: str,
    float_buffer: bool = False,
) -> bpy.types.Image:
    """Create a private image; Blender may suffix the display name."""
    image = bpy.data.images.new(
        name=name, width=width, height=height, alpha=True, float_buffer=float_buffer
    )
    resources.append(image)
    image[_RESOURCE] = True
    set_texture_colorspace(image, colorspace)
    image.alpha_mode = "CHANNEL_PACKED"
    image.pixels.foreach_set(pixels)
    image.pack()
    check_texture_colorspace(image, colorspace)
    return image


def _u8_to_blender_rgba(tex: dict[str, Any]) -> array:
    """Keep encoded RGB/A and flip ABI top-down rows for Blender."""
    width, height, channels = (int(tex[k]) for k in ("width", "height", "channels"))
    raw = tex["bytes"]
    if width <= 0 or height <= 0 or channels not in (3, 4):
        raise ValueError("Invalid ABI RGB(A) texture dimensions or channel count")
    if len(raw) != width * height * channels:
        raise ValueError("ABI texture length does not match its dimensions")
    out = array("f")
    rgba = channels == 4
    row = width * channels
    values = tuple(i / 255.0 for i in range(256))
    for offset in range((height - 1) * row, -1, -row):
        chunk = raw[offset : offset + row]
        if rgba:
            out.extend(map(values.__getitem__, chunk))
        else:
            for r, g, b in zip(chunk[0::3], chunk[1::3], chunk[2::3]):
                out.extend((values[r], values[g], values[b], 1.0))
    return out


def _u16_to_blender_rgba(disp: dict[str, Any]) -> array:
    width, height = (int(disp[k]) for k in ("width", "height"))
    values = disp["values"]
    if width <= 0 or height <= 0 or len(values) != width * height:
        raise ValueError("Invalid ABI displacement texture dimensions or length")
    out = array("f")
    for offset in range((height - 1) * width, -1, -width):
        for encoded in values[offset : offset + width]:
            value = encoded / 65535.0
            out.extend((value, value, value, 1.0))
    return out


def _valid_optics_v1(tex: dict[str, Any] | None, info: dict[str, int], beta: float) -> bool:
    # This texture kind fixes the byte layout and baked rest-fit semantics in ABI v1.
    if tex is None or not (info.get("result_flags", 0) & _OPTICS_V1_FLAG):
        return False
    width, height = tex["width"], tex["height"]
    return (
        tex.get("color_space") == 0
        and tex["channels"] == 3
        and 256 <= width == height <= 1024
        and width == info.get("texture_resolution")
        and width == info.get("optics_v1_width")
        and height == info.get("optics_v1_height")
        and len(tex["bytes"]) == width * height * 3
        and math.isfinite(beta)
        and beta >= 0.0
    )


def _material_resources(material: bpy.types.Material) -> list:
    """Get only our generated image/group datablocks still reachable from this material."""
    found = []
    seen = set()

    def visit(tree):
        if tree is None:
            return
        for node in tree.nodes:
            for resource in (getattr(node, "node_tree", None), getattr(node, "image", None)):
                if resource is None or not resource.get(_RESOURCE) or resource in seen:
                    continue
                seen.add(resource)
                found.append(resource)
                if isinstance(resource, bpy.types.NodeTree):
                    visit(resource)

    visit(material.node_tree)
    return found


def discard_unused_material(material: bpy.types.Material, resources: list | None = None) -> None:
    """Release only our unused IDs, without unlinking another user's datablocks."""
    if material.users or not material.get(_MANAGED):
        return
    if resources is None:
        resources = _material_resources(material)
    bpy.data.materials.remove(material)
    for resource in resources:
        if isinstance(resource, bpy.types.NodeTree) and not resource.users:
            bpy.data.node_groups.remove(resource)
    for resource in resources:
        if isinstance(resource, bpy.types.Image) and not resource.users:
            bpy.data.images.remove(resource)


def _ensure_optics_v1_group(
    group_name: str,
    optics_image: bpy.types.Image,
    resources: list | None = None,
) -> bpy.types.NodeTree:
    """Create a private editable Optics V1 angular occlusion group."""
    group = bpy.data.node_groups.new(group_name, "ShaderNodeTree")
    if resources is not None:
        resources.append(group)
    group[_RESOURCE] = True

    group.interface.new_socket(name="UV", in_out="INPUT", socket_type="NodeSocketVector")
    beta_sock = group.interface.new_socket(
        name="Fresnel Beta", in_out="INPUT", socket_type="NodeSocketFloat"
    )
    beta_sock.default_value = 1.05
    fallback_sock = group.interface.new_socket(
        name="Baked Alpha", in_out="INPUT", socket_type="NodeSocketFloat"
    )
    fallback_sock.default_value = 1.0
    min_cos_sock = group.interface.new_socket(
        name="Min Cosine", in_out="INPUT", socket_type="NodeSocketFloat"
    )
    min_cos_sock.default_value = 0.09
    group.interface.new_socket(name="Opacity", in_out="OUTPUT", socket_type="NodeSocketFloat")
    group.interface.new_socket(name="Coverage", in_out="OUTPUT", socket_type="NodeSocketFloat")

    def node(kind: str, label: str, col: int, row: int) -> bpy.types.Node:
        n = group.nodes.new(kind)
        n.label = label
        n.location = (col * 200, row * -155)
        return n

    def math_node(
        op: str, label: str, col: int, row: int, *operands: Any, clamp: bool = False
    ) -> bpy.types.NodeSocket:
        n = node("ShaderNodeMath", label, col, row)
        n.operation = op
        n.use_clamp = clamp
        for idx, val in enumerate(operands):
            if isinstance(val, (int, float)):
                n.inputs[idx].default_value = float(val)
            else:
                group.links.new(val, n.inputs[idx])
        return n.outputs[0]

    gin = node("NodeGroupInput", "Inputs", 0, 0)
    uv = gin.outputs["UV"]
    beta = gin.outputs["Fresnel Beta"]
    fallback = gin.outputs["Baked Alpha"]
    min_cos = gin.outputs["Min Cosine"]

    split = node("ShaderNodeSeparateXYZ", "Separate UV", 1, 0)
    group.links.new(uv, split.inputs[0])
    half_texel = 0.5 / max(1, int(optics_image.size[1]))
    lo = math_node("MAXIMUM", "Clamp V bottom", 2, 1, split.outputs["Y"], half_texel)
    v = math_node("MINIMUM", "Clamp V top", 3, 1, lo, 1.0 - half_texel)
    uv_clamped = node("ShaderNodeCombineXYZ", "Repeat U, clamp V", 4, 0)
    group.links.new(split.outputs["X"], uv_clamped.inputs["X"])
    group.links.new(v, uv_clamped.inputs["Y"])

    footprint = node("ShaderNodeTexImage", "OpticsV1 (linear RGB)", 5, 0)
    footprint.image = optics_image
    footprint.extension = "REPEAT"
    group.links.new(uv_clamped.outputs[0], footprint.inputs["Vector"])

    channels = node("ShaderNodeSeparateColor", "R=Cov G=Cov*T0 B=Static", 7, 0)
    channels.mode = "RGB"
    group.links.new(footprint.outputs["Color"], channels.inputs[0])
    coverage = channels.outputs["Red"]
    covered_t = channels.outputs["Green"]
    residual = channels.outputs["Blue"]

    geo = node("ShaderNodeNewGeometry", "Unperturbed normal", 5, 3)
    dot = node("ShaderNodeVectorMath", "N dot V", 6, 3)
    dot.operation = "DOT_PRODUCT"
    group.links.new(geo.outputs["Normal"], dot.inputs[0])
    group.links.new(geo.outputs["Incoming"], dot.inputs[1])
    cosine = math_node("ABSOLUTE", "Two-sided |N.V|", 7, 3, dot.outputs["Value"], clamp=True)
    bounded_cos = math_node("MAXIMUM", "Clamp grazing", 8, 3, cosine, min_cos)
    neg_beta = math_node("MULTIPLY", "-Fresnel Beta", 8, 4, beta, -1.0)
    path = math_node("POWER", "Relative optical path", 9, 3, bounded_cos, neg_beta)

    safe_cov = math_node("MAXIMUM", "Guard open pores", 8, 1, coverage, 1e-6)
    t0 = math_node("DIVIDE", "Normal yarn T0", 9, 1, covered_t, safe_cov, clamp=True)
    t_oblique = math_node("POWER", "Oblique yarn T", 10, 1, t0, path)
    # Guard t0 == 0 so completely opaque yarn never produces undefined 0^p
    t0_pos = math_node("GREATER_THAN", "t0 > 0", 10, 2, t0, 0.0)
    t_safe = math_node("MULTIPLY", "Safe oblique T", 11, 1, t_oblique, t0_pos)
    strand_op = math_node("SUBTRACT", "1 - T", 12, 1, 1.0, t_safe)
    dynamic_op = math_node("MULTIPLY", "Coverage * (1 - T)", 13, 1, coverage, strand_op)
    raw_opacity = math_node("ADD", "Static + dynamic", 14, 0, residual, dynamic_op, clamp=True)

    # Match the CPU guard for filtered coverage and covered transmission.
    partition = math_node("ADD", "Coverage + static", 11, 4, coverage, residual)
    invalid_partition = math_node(
        "GREATER_THAN", "Invalid coverage partition", 12, 4, partition, 1.0 + 4.0 * 2**-23
    )
    invalid_transmission = math_node("GREATER_THAN", "G > R", 12, 5, covered_t, coverage)
    invalid_beta = math_node("LESS_THAN", "Invalid beta", 12, 6, beta, 0.0)
    invalid = math_node("MAXIMUM", "Invalid channels", 13, 4, invalid_partition, invalid_transmission)
    invalid = math_node("MAXIMUM", "Invalid data", 14, 4, invalid, invalid_beta)
    delta = math_node("SUBTRACT", "Static fallback delta", 15, 1, fallback, raw_opacity)
    opacity = math_node("MULTIPLY_ADD", "Validated opacity", 16, 0, invalid, delta, raw_opacity, clamp=True)

    gout = node("NodeGroupOutput", "Outputs", 17, 0)
    group.links.new(opacity, gout.inputs["Opacity"])
    group.links.new(coverage, gout.inputs["Coverage"])
    return group


def _ensure_layered_normals_group(resources: list) -> bpy.types.NodeTree:
    """Create a private shortest-arc macro + micro normal layering group."""
    group = bpy.data.node_groups.new(LAYERED_NORMALS_GROUP_NAME, "ShaderNodeTree")
    resources.append(group)
    group[_RESOURCE] = True

    for name in ("Surface", "Baked", "Micro"):
        group.interface.new_socket(name=name, in_out="INPUT", socket_type="NodeSocketVector")
    group.interface.new_socket(name="Normal", in_out="OUTPUT", socket_type="NodeSocketVector")

    def node(kind: str, col: int, row: int) -> bpy.types.Node:
        n = group.nodes.new(kind)
        n.location = (col * 180, row * -160)
        return n

    def op_node(
        kind: str, op: str, inputs: tuple[tuple[int, Any], ...], out_name: str, col: int, row: int
    ) -> bpy.types.NodeSocket:
        n = node(kind, col, row)
        n.operation = op
        for idx, val in inputs:
            sock = n.inputs[idx]
            if isinstance(val, bpy.types.NodeSocket):
                group.links.new(val, sock)
            else:
                sock.default_value = val
        return n.outputs[out_name]

    def vec(op: str, *args: tuple[int, Any], at: tuple[int, int], out: str = "Vector") -> bpy.types.NodeSocket:
        return op_node("ShaderNodeVectorMath", op, args, out, *at)

    def scl(op: str, a: Any, b: Any, *, at: tuple[int, int]) -> bpy.types.NodeSocket:
        return op_node("ShaderNodeMath", op, ((0, a), (1, b)), "Value", *at)

    gin = node("NodeGroupInput", 0, 0).outputs
    surface, base, detail = (
        vec("NORMALIZE", (0, gin[name]), at=(1, i))
        for i, name in enumerate(("Surface", "Baked", "Micro"))
    )
    axis = vec("CROSS_PRODUCT", (0, surface), (1, base), at=(2, 0))
    cosine = vec("DOT_PRODUCT", (0, surface), (1, base), at=(2, 1), out="Value")
    first = vec("CROSS_PRODUCT", (0, axis), (1, detail), at=(3, 0))
    second = vec("CROSS_PRODUCT", (0, axis), (1, first), at=(4, 0))
    denom = scl("MAXIMUM", scl("ADD", 1.0, cosine, at=(3, 1)), 1e-5, at=(4, 1))
    corr = vec("SCALE", (0, second), (3, scl("DIVIDE", 1.0, denom, at=(5, 1))), at=(6, 0))
    rotated = vec("ADD", (0, vec("ADD", (0, detail), (1, first), at=(6, 2))), (1, corr), at=(7, 0))
    valid = scl("GREATER_THAN", cosine, -0.99999, at=(7, 1))
    delta = vec("SUBTRACT", (0, rotated), (1, base), at=(8, 0))
    combined = vec("MULTIPLY_ADD", (0, delta), (1, valid), (2, base), at=(9, 0))
    normal = vec("NORMALIZE", (0, combined), at=(10, 0))
    group.links.new(normal, node("NodeGroupOutput", 11, 0).inputs["Normal"])
    return group


def _dx_to_opengl_node(
    tree: bpy.types.NodeTree, color_socket: bpy.types.NodeSocket, loc: tuple[float, float]
) -> bpy.types.NodeSocket:
    conv = tree.nodes.new("ShaderNodeVectorMath")
    conv.operation = "MULTIPLY_ADD"
    conv.label = "DirectX Y- to OpenGL Y+"
    conv.location = loc
    conv.inputs[1].default_value = (1.0, -1.0, 1.0)
    conv.inputs[2].default_value = (0.0, 1.0, 0.0)
    tree.links.new(color_socket, conv.inputs[0])
    return conv.outputs["Vector"]


def _valid_knit_axis(tex, micro_normal):
    """An optional linear RGBA8 line field on the same periodic grid as micro normals."""
    if tex is None:
        return False
    width, height = tex["width"], tex["height"]
    return (
        tex.get("color_space") == 0
        and tex["channels"] == 4
        and 64 <= width == height <= 1024
        and (width, height) == (micro_normal["width"], micro_normal["height"])
        and len(tex["bytes"]) == width * height * 4
    )


def _link_knit_axis(tree, resources, name, tex, vector, uv_tangent, bsdf):
    """Filter double-angle moments and transform the UV axis in Blender's Mikk frame."""
    def node(kind, label, x, y):
        n = tree.nodes.new(kind)
        n.label = label
        n.location = (x, y)
        return n

    link = tree.links.new

    def math_node(operation, label, col, row, *values):
        n = node("ShaderNodeMath", label, col, row)
        n.operation = operation
        for socket, value in zip(n.inputs, values):
            if isinstance(value, bpy.types.NodeSocket):
                link(value, socket)
            else:
                socket.default_value = value
        return n.outputs[0]

    def vector_node(operation, label, col, row, *values, scale=None):
        n = node("ShaderNodeVectorMath", label, col, row)
        n.operation = operation
        for socket, value in zip(n.inputs, values):
            if isinstance(value, bpy.types.NodeSocket):
                link(value, socket)
            else:
                socket.default_value = value
        if scale is not None:
            link(scale, n.inputs["Scale"])
        return n.outputs["Value" if operation in ("DOT_PRODUCT", "LENGTH") else "Vector"]

    def direction_basis(label, color, row):
        # The UV Normal Map node exposes the signed native Mikk basis, but
        # Cycles transforms its output as a normal, not a direction. Undo
        # the dual transform before applying the ordinary object transform.
        normal_map = node("ShaderNodeNormalMap", f"Mikk {label} basis", -3160, row)
        normal_map.space = "TANGENT"
        normal_map.uv_map = "UVMap"
        normal_map.inputs["Strength"].default_value = 1.0
        normal_map.inputs["Color"].default_value = color
        local = node("ShaderNodeVectorTransform", f"{label} normal to object", -2960, row)
        local.vector_type = "NORMAL"
        local.convert_from, local.convert_to = "WORLD", "OBJECT"
        link(normal_map.outputs["Normal"], local.inputs["Vector"])
        world = node("ShaderNodeVectorTransform", f"{label} direction to world", -2760, row)
        world.vector_type = "VECTOR"
        world.convert_from, world.convert_to = "OBJECT", "WORLD"
        link(local.outputs["Vector"], world.inputs["Vector"])
        return world.outputs["Vector"]

    image = node("ShaderNodeTexImage", "Knit axis (Non-Color)", -1670, -1250)
    image.image = _new_packed_image(
        resources, f"{name}_KnitAxis", int(tex["width"]), int(tex["height"]),
        _u8_to_blender_rgba(tex), colorspace="Non-Color",
    )
    link(vector, image.inputs["Vector"])
    decode = node("ShaderNodeVectorMath", "Decode double angle", -1450, -1250)
    decode.operation = "MULTIPLY_ADD"
    link(image.outputs["Color"], decode.inputs[0])
    decode.inputs[1].default_value = (255 / 127, 255 / 127, 0)
    decode.inputs[2].default_value = (-128 / 127, -128 / 127, 0)

    xy = node("ShaderNodeSeparateXYZ", "Loop moment", -1230, -1250)
    link(decode.outputs["Vector"], xy.inputs[0])
    angle2 = math_node("ARCTAN2", "Twice the axis angle", -1030, -1250,
                       xy.outputs["Y"], xy.outputs["X"])
    angle = math_node("MULTIPLY", "Axis angle in UV", -830, -1250, angle2, 0.5)
    u = math_node("COSINE", "Axis U", -630, -1250, angle)
    v = math_node("SINE", "Axis V", -630, -1450, angle)
    t = direction_basis("U", (1.0, 0.5, 0.5, 1.0), -2070)
    b = direction_basis("V", (0.5, 1.0, 0.5, 1.0), -2350)
    n = node("ShaderNodeNewGeometry", "Knit surface normal", -2760, -2650).outputs["Normal"]
    # Construct an orthonormal world frame after transforming the basis:
    # nonuniform object scale must not shear or stretch the decoded angle.
    dot = vector_node("DOT_PRODUCT", "U normal component", -2560, -2070, t, n)
    normal_part = vector_node("SCALE", "Normal projection", -2360, -2070, n, scale=dot)
    projected = vector_node("SUBTRACT", "Project U to surface", -2160, -2070, t, normal_part)
    t = vector_node("NORMALIZE", "World tangent U", -1960, -2070, projected)
    unsigned_b = vector_node("CROSS_PRODUCT", "World perpendicular V", -1760, -2070, n, t)
    unsigned_b = vector_node("NORMALIZE", "Unit perpendicular V", -1560, -2070, unsigned_b)
    handedness = vector_node("DOT_PRODUCT", "Mikk handedness", -1360, -2350, b, unsigned_b)
    sign = math_node("SIGN", "Signed V basis", -1160, -2350, handedness)
    b = vector_node("SCALE", "World tangent V", -960, -2070, unsigned_b, scale=sign)
    along_u = vector_node("SCALE", "Knit direction along U", -760, -2070, t, scale=u)
    along_v = vector_node("SCALE", "Knit direction along V", -760, -2270, b, scale=v)
    world_axis = vector_node("ADD", "Knit axis in world", -560, -2130, along_u, along_v)
    link(world_axis, bsdf.inputs["Tangent"])
    bsdf.inputs["Anisotropic Rotation"].default_value = 0.0

    # Porosity, conflicting directions, missing tangents and numerical zero
    # must not create spurious anisotropy.
    coherence = node("ShaderNodeVectorMath", "Covered coherence", -1230, -1590)
    coherence.operation = "LENGTH"
    link(decode.outputs["Vector"], coherence.inputs[0])
    amount = coherence.outputs["Value"]
    nonzero = math_node("GREATER_THAN", "Nonzero coherence", -1030, -1590, amount, 1e-6)
    tangent_length = node("ShaderNodeVectorMath", "UV tangent available", -1230, -1800)
    tangent_length.operation = "LENGTH"
    link(uv_tangent, tangent_length.inputs[0])
    has_tangent = math_node("GREATER_THAN", "Nonzero UV tangent", -1030, -1800,
                            tangent_length.outputs["Value"], 1e-6)
    valid = math_node("MULTIPLY", "Knit axis available", -830, -1700, nonzero, has_tangent)
    parity_magnitude = math_node("ABSOLUTE", "Frame orientation magnitude", -1160, -2580, handedness)
    parity_valid = math_node("GREATER_THAN", "Frame orientation available", -960, -2580,
                             parity_magnitude, 1e-6)
    valid = math_node("MULTIPLY", "Knit world frame available", -630, -1700, valid, parity_valid)
    amount = math_node("MULTIPLY", "Valid knit coherence", -430, -1700, amount, valid)
    strength = math_node("MULTIPLY", "Knit anisotropy", -230, -1700,
                         amount, bsdf.inputs["Anisotropic"].default_value)
    strength.node.use_clamp = True
    link(strength, bsdf.inputs["Anisotropic"])


def _build_material_nodes(
    mat: bpy.types.Material,
    resources: list,
    material_data: dict[str, Any],
    asset_info: dict[str, int],
    textures: dict[str, Any],
    has_tangents: bool,
    normal_is_dx: bool,
    micro_normal_scale: tuple[float, float, float],
) -> tuple[str, dict[str, Any]]:
    mat_name = mat.name
    build_working_space = working_space_id()

    # Blender 5.3 initializes the node tree; do not use the legacy enable flag.
    tree = mat.node_tree
    if tree is None:
        raise RuntimeError("Blender 5.3 material has no shader node tree")
    nodes = tree.nodes
    links = tree.links
    nodes.clear()
    links.clear()

    out_node = nodes.new("ShaderNodeOutputMaterial")
    out_node.location = (600, 0)
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (260, 0)
    links.new(bsdf.outputs["BSDF"], out_node.inputs["Surface"])

    require_principled_contract(bsdf)

    def set_input(name: str, value: Any) -> None:
        bsdf.inputs[name].default_value = value

    bsdf.inputs["Diffuse Roughness"].default_value = float(material_data.get("base_diffuse_roughness", 0.45))
    set_input("IOR", float(material_data.get("specular_ior", 1.54)))
    # Match Blender's glTF specular mapping: 0.5 is the authored IOR's
    # normal reflectivity; 0 is the lowest host level, with host-specific grazing behavior.
    specular_level = 0.5 * float(material_data.get("specular_weight", 1.0))
    set_input("Specular IOR Level", specular_level)
    # Blender's dielectric tint is a native approximation to the shared
    # normal-incidence specular color, not a multiplier on opacity or other lobes.
    # Convert canonical Rec.709 RGB in the same way as the other color inputs.
    specular_color = material_data.get("specular_color")
    if isinstance(specular_color, list) and len(specular_color) == 3:
        set_input("Specular Tint", core_rgba_to_scene_linear(specular_color))
    specular_mode = "principled_ior_level_half_weight"
    set_input("Coat Weight", float(material_data.get("coat_weight", 0.0)))
    set_input("Coat Roughness", float(material_data.get("coat_roughness", 0.25)))
    coat_roughness_mode = "principled_coat_roughness"
    set_input("Coat IOR", float(material_data.get("coat_ior", 1.50)))
    set_input("Sheen Weight", float(material_data.get("fuzz_weight", 0.0)))
    set_input("Sheen Roughness", float(material_data.get("fuzz_roughness", 0.55)))
    bsdf.inputs["Thin Wall"].default_value = bool(material_data.get("geometry_thin_walled", True))
    # Optics V1 supplies angular visibility through Alpha. Do not add a
    # second Principled transmission path on top of that coverage model.
    bsdf.inputs["Transmission Weight"].default_value = 0.0

    bc = material_data.get("base_color")
    if isinstance(bc, list) and len(bc) == 3:
        set_input("Base Color", core_rgba_to_scene_linear(bc))
    cc = material_data.get("coat_color")
    if isinstance(cc, list) and len(cc) == 3:
        set_input("Coat Tint", core_rgba_to_scene_linear(cc))
    fc = material_data.get("fuzz_color")
    if isinstance(fc, list) and len(fc) == 3:
        set_input("Sheen Tint", core_rgba_to_scene_linear(fc))
    set_input("Roughness", float(material_data.get("specular_roughness", 0.35)))
    set_input("Metallic", float(material_data.get("base_metalness", 0.0)))

    uv_node = nodes.new("ShaderNodeUVMap")
    uv_node.uv_map = "UVMap"
    uv_node.location = (-900, 0)

    # Tangent / anisotropy with explicit degradation when tangents are unavailable.
    if has_tangents:
        tangent_node = nodes.new("ShaderNodeTangent")
        tangent_node.direction_type = "UV_MAP"
        tangent_node.uv_map = "UVMap"
        tangent_node.location = (-200, -450)
        set_input("Anisotropic", float(material_data.get("specular_roughness_anisotropy", 0.0)))
        links.new(tangent_node.outputs["Tangent"], bsdf.inputs["Tangent"])
        tangent_mode = "uv_tangent_anisotropic"
    else:
        set_input("Anisotropic", 0.0)
        tangent_mode = "isotropic_fallback_no_tangents"

    # BaseColor (sRGB RGB, linear A)
    base_tex_data = textures.get("base_color")
    base_img_node = None
    if base_tex_data is not None:
        base_img = _new_packed_image(
            resources,
            f"{mat_name}_BaseColor",
            int(base_tex_data["width"]),
            int(base_tex_data["height"]),
            _u8_to_blender_rgba(base_tex_data),
            colorspace="sRGB",
        )
        base_img_node = nodes.new("ShaderNodeTexImage")
        base_img_node.label = "BaseColor (sRGB, linear A)"
        base_img_node.image = base_img
        base_img_node.location = (-480, 320)
        links.new(uv_node.outputs["UV"], base_img_node.inputs["Vector"])
        links.new(base_img_node.outputs["Color"], bsdf.inputs["Base Color"])

    # ORM (linear Non-Color: R=AO, G=Roughness, B=Metallic)
    orm_tex_data = textures.get("orm")
    if orm_tex_data is not None:
        orm_img = _new_packed_image(
            resources,
            f"{mat_name}_ORM",
            int(orm_tex_data["width"]),
            int(orm_tex_data["height"]),
            _u8_to_blender_rgba(orm_tex_data),
            colorspace="Non-Color",
        )
        orm_node = nodes.new("ShaderNodeTexImage")
        orm_node.label = "ORM (Non-Color)"
        orm_node.image = orm_img
        orm_node.location = (-480, 40)
        links.new(uv_node.outputs["UV"], orm_node.inputs["Vector"])
        sep = nodes.new("ShaderNodeSeparateColor")
        sep.mode = "RGB"
        sep.location = (-160, 40)
        links.new(orm_node.outputs["Color"], sep.inputs[0])
        links.new(sep.outputs["Green"], bsdf.inputs["Roughness"])
        links.new(sep.outputs["Blue"], bsdf.inputs["Metallic"])

    # Optics V1 angular occlusion (replaces baked alpha; never multiplies with it)
    ext = material_data.get("stocking_ext") or {}
    fresnel_beta = float(ext.get("fresnel_beta", 1.05))
    optics_tex_data = textures.get("optics_v1")
    optics_metadata_valid = _valid_optics_v1(optics_tex_data, asset_info, fresnel_beta)
    if optics_metadata_valid:
        optics_img = _new_packed_image(
            resources,
            f"{mat_name}_OpticsV1",
            int(optics_tex_data["width"]),
            int(optics_tex_data["height"]),
            _u8_to_blender_rgba(optics_tex_data),
            colorspace="Non-Color",
        )
        optics_group = _ensure_optics_v1_group(
            f"{OPTICS_GROUP_NAME} ({mat_name})", optics_img, resources
        )
        og_node = nodes.new("ShaderNodeGroup")
        og_node.node_tree = optics_group
        og_node.label = "Reachin Optics V1 (replaces alpha)"
        og_node.location = (-160, -180)
        og_node.inputs["Fresnel Beta"].default_value = fresnel_beta
        og_node.inputs["Min Cosine"].default_value = 0.09
        if base_img_node is not None:
            links.new(base_img_node.outputs["Alpha"], og_node.inputs["Baked Alpha"])
        else:
            og_node.inputs["Baked Alpha"].default_value = float(
                material_data.get("geometry_opacity", 1.0)
            )
        links.new(uv_node.outputs["UV"], og_node.inputs["UV"])
        links.new(og_node.outputs["Opacity"], bsdf.inputs["Alpha"])
        optics_mode = "optics_v1"
    elif base_img_node is not None:
        links.new(base_img_node.outputs["Alpha"], bsdf.inputs["Alpha"])
        optics_mode = "static_alpha_fallback"
    else:
        set_input("Alpha", float(material_data.get("geometry_opacity", 1.0)))
        optics_mode = "scalar_opacity_fallback"

    # Macro normal & micro detail normal layering
    macro_normal_socket = None
    norm_tex_data = textures.get("normal")
    if has_tangents and norm_tex_data is not None:
        norm_img = _new_packed_image(
            resources,
            f"{mat_name}_Normal",
            int(norm_tex_data["width"]),
            int(norm_tex_data["height"]),
            _u8_to_blender_rgba(norm_tex_data),
            colorspace="Non-Color",
        )
        norm_node = nodes.new("ShaderNodeTexImage")
        norm_node.label = "Normal (Non-Color)"
        norm_node.image = norm_img
        norm_node.location = (-600, -340)
        links.new(uv_node.outputs["UV"], norm_node.inputs["Vector"])
        col_sock = norm_node.outputs["Color"]
        if normal_is_dx:
            col_sock = _dx_to_opengl_node(tree, col_sock, (-380, -340))
        nmap = nodes.new("ShaderNodeNormalMap")
        nmap.label = "Macro Normal"
        nmap.uv_map = "UVMap"
        nmap.location = (-200, -340)
        links.new(col_sock, nmap.inputs["Color"])
        macro_normal_socket = nmap.outputs["Normal"]

    micro_normal_socket = None
    micro_tex_data = textures.get("micro_detail_normal")
    if has_tangents and micro_tex_data is not None:
        micro_img = _new_packed_image(
            resources,
            f"{mat_name}_MicroDetail_Normal",
            int(micro_tex_data["width"]),
            int(micro_tex_data["height"]),
            _u8_to_blender_rgba(micro_tex_data),
            colorspace="Non-Color",
        )
        mapping = nodes.new("ShaderNodeMapping")
        mapping.label = "Micro Tile Scale"
        mapping.location = (-780, -600)
        mapping.inputs["Scale"].default_value = micro_normal_scale
        links.new(uv_node.outputs["UV"], mapping.inputs["Vector"])
        axis = textures.get("micro_knit_axis")
        if _valid_knit_axis(axis, micro_tex_data):
            _link_knit_axis(
                tree, resources, mat_name, axis, mapping.outputs["Vector"],
                tangent_node.outputs["Tangent"], bsdf,
            )
            tangent_mode = "micro_knit_axis"
        micro_node = nodes.new("ShaderNodeTexImage")
        micro_node.label = "MicroDetail_Normal (Non-Color)"
        micro_node.image = micro_img
        micro_node.location = (-600, -600)
        links.new(mapping.outputs["Vector"], micro_node.inputs["Vector"])
        m_col_sock = micro_node.outputs["Color"]
        if normal_is_dx:
            m_col_sock = _dx_to_opengl_node(tree, m_col_sock, (-380, -600))
        micro_nmap = nodes.new("ShaderNodeNormalMap")
        micro_nmap.label = "Micro Normal"
        micro_nmap.uv_map = "UVMap"
        micro_nmap.inputs["Strength"].default_value = 0.35
        micro_nmap.location = (-200, -600)
        links.new(m_col_sock, micro_nmap.inputs["Color"])
        micro_normal_socket = micro_nmap.outputs["Normal"]

    if macro_normal_socket is not None and micro_normal_socket is not None:
        geo_n = nodes.new("ShaderNodeNewGeometry")
        geo_n.location = (-200, -240)
        layered_group = _ensure_layered_normals_group(resources)
        ln_node = nodes.new("ShaderNodeGroup")
        ln_node.node_tree = layered_group
        ln_node.label = "Baked + micro normal"
        ln_node.location = (30, -400)
        links.new(geo_n.outputs["Normal"], ln_node.inputs["Surface"])
        links.new(macro_normal_socket, ln_node.inputs["Baked"])
        links.new(micro_normal_socket, ln_node.inputs["Micro"])
        links.new(ln_node.outputs["Normal"], bsdf.inputs["Normal"])
        normal_mode = "layered_macro_micro"
    elif macro_normal_socket is not None:
        links.new(macro_normal_socket, bsdf.inputs["Normal"])
        normal_mode = "macro_only"
    elif micro_normal_socket is not None:
        links.new(micro_normal_socket, bsdf.inputs["Normal"])
        normal_mode = "micro_only"
    else:
        normal_mode = "mesh_normals_only"

    # Read the 16-bit source as a bump channel; no geometry displacement.
    disp_data = textures.get("displacement_u16")
    if disp_data is not None:
        disp_img = _new_packed_image(
            resources,
            f"{mat_name}_Displacement16",
            int(disp_data["width"]),
            int(disp_data["height"]),
            _u16_to_blender_rgba(disp_data),
            colorspace="Non-Color",
            float_buffer=True,
        )
        disp_tex = nodes.new("ShaderNodeTexImage")
        disp_tex.label = "Displacement16 (Non-Color)"
        disp_tex.image = disp_img
        disp_tex.location = (0, -700)
        links.new(uv_node.outputs["UV"], disp_tex.inputs["Vector"])
        disp_node = nodes.new("ShaderNodeDisplacement")
        disp_node.location = (300, -560)
        disp_node.inputs["Midlevel"].default_value = 0.5
        disp_node.inputs["Scale"].default_value = 0.0015
        links.new(disp_tex.outputs["Color"], disp_node.inputs["Height"])
        links.new(disp_node.outputs["Displacement"], out_node.inputs["Displacement"])
        mat.displacement_method = "BUMP"
        displacement_mode = "displacement_16_bump_only"
    else:
        displacement_mode = "none"

    capabilities = {
        "optics_mode": optics_mode,
        "optics_v1_input": (
            "verified_abi_v1" if optics_metadata_valid else
            ("invalid_abi_v1" if optics_tex_data is not None else "disabled_or_missing")
        ),
        "tangent_mode": tangent_mode,
        "specular_weight_mode": specular_mode,
        "coat_roughness_mode": coat_roughness_mode,
        "normal_mode": normal_mode,
        "normal_convention": "direct_x_flipped_to_opengl" if normal_is_dx else "open_g_l",
        "displacement_mode": displacement_mode,
        "micro_normal_scale": list(micro_normal_scale),
        "fresnel_beta": fresnel_beta,
        "unsupported_or_approximated": UNSUPPORTED_OR_APPROXIMATED,
        "texture_resolution": int(asset_info.get("texture_resolution", 0)),
        "engine_capabilities": engine_capability_receipt(
            mat, bsdf, out_node, material_data, has_tangents=has_tangents,
            tangent_mode=tangent_mode, normal_mode=normal_mode, optics_mode=optics_mode,
            host_version=tuple(bpy.app.version), build_hash=bpy.app.build_hash.decode("ascii", errors="replace"),
            active_engine=bpy.context.scene.render.engine,
        ),
    }
    capabilities["color_management"] = {
        "canonical_rgb": CORE_RGB_SPACE, "build_working_space": build_working_space,
    }
    mat["reachin_optics_capabilities"] = json.dumps(capabilities)
    summary = (
        f"{optics_mode} · {tangent_mode} · {normal_mode} "
        f"· approx={len(UNSUPPORTED_OR_APPROXIMATED)}"
    )
    return summary, capabilities


def build_or_update_stocking_material(
    stocking_obj: bpy.types.Object,
    material_data: dict[str, Any],
    asset_info: dict[str, int],
    textures: dict[str, Any] | None = None,
    has_tangents: bool = True,
    normal_is_dx: bool = True,
    micro_normal_scale: tuple[float, float, float] = (6.0, 6.0, 1.0),
) -> tuple[str, dict[str, Any]]:
    """Build isolated datablocks before assigning a new generated material.

    Production calls this on a staged mesh. The caller can dispose of the
    unused old material after committing the mesh swap.
    """
    old_material = next(
        (material for material in stocking_obj.data.materials if material and material.get(_MANAGED)),
        None,
    )
    name = old_material.name if old_material else f"{stocking_obj.name}_Mat"
    material = bpy.data.materials.new(name)
    material[_MANAGED] = True
    resources = []
    try:
        result = _build_material_nodes(
            material, resources, material_data, asset_info, textures or {},
            has_tangents, normal_is_dx, micro_normal_scale,
        )
        slots = stocking_obj.data.materials
        if old_material is not None:
            index = next(i for i, current in enumerate(slots) if current == old_material)
            slots[index] = material
        else:
            index = len(slots)
            slots.append(material)
        if stocking_obj.data.polygons:
            stocking_obj.data.polygons.foreach_set(
                "material_index", array("i", [index]) * len(stocking_obj.data.polygons)
            )
        stocking_obj.reachin_stockings.material_name = material.name
    except Exception:
        discard_unused_material(material, resources)
        raise
    return result


def on_stocking_generated(
    stocking_obj: bpy.types.Object,
    material_data: dict[str, Any],
    asset_info: dict[str, int],
    textures: dict[str, Any] | None = None,
    has_tangents: bool = True,
    normal_is_dx: bool = True,
    micro_normal_scale: tuple[float, float, float] = (6.0, 6.0, 1.0),
) -> tuple[str, dict[str, Any]]:
    return build_or_update_stocking_material(
        stocking_obj, material_data, asset_info, textures,
        has_tangents, normal_is_dx, micro_normal_scale,
    )
