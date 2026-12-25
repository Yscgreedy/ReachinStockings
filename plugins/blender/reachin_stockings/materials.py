"""Native Blender 4.2+/5.x optical material builder for ReachinStockings (#66).

Rebuilds OpenPBR 1.0 Principled BSDF, editable Optics V1 angular occlusion,
and shortest-arc Layered Normals directly from in-memory C ABI textures and
parameters—without Studio, intermediate GLB, or external texture files.
"""

from __future__ import annotations

import json
from typing import Any

import bpy

UNSUPPORTED_OR_APPROXIMATED = [
    "cylindrical_filament_lobe",
    "coat_darkening",
    "coat_roughness_anisotropy",
    "studio_strip_softbox_and_tension_luster",
    "kubelka_munk_inter_reflection_and_micro_glint",
]

OPTICS_GROUP_NAME = "Reachin Optics V1"
LAYERED_NORMALS_GROUP_NAME = "Reachin Layered Normals"


def _upsert_packed_image(
    name: str,
    width: int,
    height: int,
    rgba_floats_bottom_up: list[float],
    colorspace: str,
    float_buffer: bool = False,
) -> bpy.types.Image:
    """Create or update a packed Blender Image in place."""
    img = bpy.data.images.get(name)
    if (
        img is None
        or tuple(img.size) != (width, height)
        or bool(img.is_float) != float_buffer
    ):
        if img is not None:
            bpy.data.images.remove(img)
        img = bpy.data.images.new(
            name=name,
            width=width,
            height=height,
            alpha=True,
            float_buffer=float_buffer,
        )
    img.colorspace_settings.name = colorspace
    img.alpha_mode = "CHANNEL_PACKED"
    img.pixels.foreach_set(rgba_floats_bottom_up)
    img.pack()
    return img


def _u8_to_blender_rgba(tex: dict[str, Any]) -> list[float]:
    """Convert top-to-bottom RGB8 or RGBA8 raw bytes into bottom-to-top RGBA floats."""
    w = int(tex["width"])
    h = int(tex["height"])
    ch = int(tex["channels"])
    raw: bytes = tex["bytes"]
    inv = 1.0 / 255.0
    out = [1.0] * (w * h * 4)
    row_bytes = w * ch
    for y in range(h):
        src_row = (h - 1 - y) * row_bytes
        dst_row = y * w * 4
        if ch == 4:
            for x in range(w):
                si = src_row + x * 4
                di = dst_row + x * 4
                out[di] = raw[si] * inv
                out[di + 1] = raw[si + 1] * inv
                out[di + 2] = raw[si + 2] * inv
                out[di + 3] = raw[si + 3] * inv
        elif ch == 3:
            for x in range(w):
                si = src_row + x * 3
                di = dst_row + x * 4
                out[di] = raw[si] * inv
                out[di + 1] = raw[si + 1] * inv
                out[di + 2] = raw[si + 2] * inv
                out[di + 3] = 1.0
        else:
            raise ValueError(f"Unsupported texture channel count: {ch}")
    return out


def _u16_to_blender_rgba(disp: dict[str, Any]) -> list[float]:
    """Convert top-to-bottom u16 grayscale buffer into bottom-to-top RGBA floats."""
    w = int(disp["width"])
    h = int(disp["height"])
    vals = disp["values"]
    inv = 1.0 / 65535.0
    out = [1.0] * (w * h * 4)
    for y in range(h):
        src_row = (h - 1 - y) * w
        dst_row = y * w * 4
        for x in range(w):
            v = vals[src_row + x] * inv
            di = dst_row + x * 4
            out[di] = v
            out[di + 1] = v
            out[di + 2] = v
            out[di + 3] = 1.0
    return out


def _clear_and_reset_tree(tree: bpy.types.NodeTree) -> None:
    tree.nodes.clear()
    tree.links.clear()
    for item in list(tree.interface.items_tree):
        tree.interface.remove(item)


def _ensure_optics_v1_group(
    group_name: str,
    optics_image: bpy.types.Image,
) -> bpy.types.NodeTree:
    """Create or rebuild an editable Optics V1 angular occlusion ShaderNodeTree."""
    group = bpy.data.node_groups.get(group_name)
    if group is None or group.bl_idname != "ShaderNodeTree":
        group = bpy.data.node_groups.new(group_name, "ShaderNodeTree")
    _clear_and_reset_tree(group)

    group.interface.new_socket(name="UV", in_out="INPUT", socket_type="NodeSocketVector")
    beta_sock = group.interface.new_socket(
        name="Fresnel Beta", in_out="INPUT", socket_type="NodeSocketFloat"
    )
    beta_sock.default_value = 1.05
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
    opacity = math_node("ADD", "Static + dynamic", 14, 0, residual, dynamic_op, clamp=True)

    gout = node("NodeGroupOutput", "Outputs", 15, 0)
    group.links.new(opacity, gout.inputs["Opacity"])
    group.links.new(coverage, gout.inputs["Coverage"])
    return group


def _ensure_layered_normals_group(group_name: str = LAYERED_NORMALS_GROUP_NAME) -> bpy.types.NodeTree:
    """Create or rebuild the shortest-arc macro + micro normal layering group."""
    group = bpy.data.node_groups.get(group_name)
    if group is None or group.bl_idname != "ShaderNodeTree":
        group = bpy.data.node_groups.new(group_name, "ShaderNodeTree")
    _clear_and_reset_tree(group)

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


def build_or_update_stocking_material(
    stocking_obj: bpy.types.Object,
    material_data: dict[str, Any],
    asset_info: dict[str, int],
    textures: dict[str, Any] | None = None,
    has_tangents: bool = True,
    normal_is_dx: bool = True,
    micro_normal_scale: tuple[float, float, float] = (6.0, 6.0, 1.0),
) -> tuple[str, dict[str, Any]]:
    """Build or update the stocking's editable native Blender material in place.

    Preserves unrelated materials, user lights, world, and skin shaders.
    """
    textures = textures or {}
    mat_name = stocking_obj.reachin_stockings.material_name or f"{stocking_obj.name}_Mat"
    mat = bpy.data.materials.get(mat_name)
    if mat is None or not mat.get("reachin_managed"):
        mat = bpy.data.materials.new(name=mat_name)
        mat["reachin_managed"] = True
        mat_name = mat.name

    # Blender 5.x always initializes node_tree; avoid deprecated use_nodes write when present.
    if getattr(mat, "node_tree", None) is None:
        mat.use_nodes = True

    tree = mat.node_tree
    nodes = tree.nodes
    links = tree.links
    nodes.clear()
    links.clear()

    out_node = nodes.new("ShaderNodeOutputMaterial")
    out_node.location = (600, 0)
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (260, 0)
    links.new(bsdf.outputs["BSDF"], out_node.inputs["Surface"])

    def set_input(name: str, value: Any) -> None:
        if name in bsdf.inputs:
            bsdf.inputs[name].default_value = value

    set_input("Diffuse Roughness", float(material_data.get("base_diffuse_roughness", 0.45)))
    set_input("IOR", float(material_data.get("specular_ior", 1.54)))
    set_input("Coat Weight", float(material_data.get("coat_weight", 0.0)))
    set_input("Coat Roughness", float(material_data.get("coat_roughness", 0.25)))
    set_input("Coat IOR", float(material_data.get("coat_ior", 1.50)))
    set_input("Sheen Weight", float(material_data.get("fuzz_weight", 0.0)))
    set_input("Sheen Roughness", float(material_data.get("fuzz_roughness", 0.55)))
    set_input("Thin Wall", bool(material_data.get("geometry_thin_walled", True)))

    bc = material_data.get("base_color")
    if isinstance(bc, list) and len(bc) == 3:
        set_input("Base Color", (float(bc[0]), float(bc[1]), float(bc[2]), 1.0))
    cc = material_data.get("coat_color")
    if isinstance(cc, list) and len(cc) == 3:
        set_input("Coat Tint", (float(cc[0]), float(cc[1]), float(cc[2]), 1.0))
    fc = material_data.get("fuzz_color")
    if isinstance(fc, list) and len(fc) == 3:
        set_input("Sheen Tint", (float(fc[0]), float(fc[1]), float(fc[2]), 1.0))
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
        if "Tangent" in bsdf.inputs:
            links.new(tangent_node.outputs["Tangent"], bsdf.inputs["Tangent"])
        tangent_mode = "uv_tangent_anisotropic"
    else:
        set_input("Anisotropic", 0.0)
        tangent_mode = "isotropic_fallback_no_tangents"

    # BaseColor (sRGB RGB, linear A)
    base_tex_data = textures.get("base_color")
    base_img_node = None
    if base_tex_data is not None:
        base_img = _upsert_packed_image(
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
        orm_img = _upsert_packed_image(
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
    if optics_tex_data is not None:
        optics_img = _upsert_packed_image(
            f"{mat_name}_OpticsV1",
            int(optics_tex_data["width"]),
            int(optics_tex_data["height"]),
            _u8_to_blender_rgba(optics_tex_data),
            colorspace="Non-Color",
        )
        optics_group = _ensure_optics_v1_group(f"{OPTICS_GROUP_NAME} ({mat_name})", optics_img)
        og_node = nodes.new("ShaderNodeGroup")
        og_node.node_tree = optics_group
        og_node.label = "Reachin Optics V1 (replaces alpha)"
        og_node.location = (-160, -180)
        og_node.inputs["Fresnel Beta"].default_value = fresnel_beta
        og_node.inputs["Min Cosine"].default_value = 0.09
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
    if norm_tex_data is not None:
        norm_img = _upsert_packed_image(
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
        nmap.location = (-200, -340)
        links.new(col_sock, nmap.inputs["Color"])
        macro_normal_socket = nmap.outputs["Normal"]

    micro_normal_socket = None
    micro_tex_data = textures.get("micro_detail_normal")
    if micro_tex_data is not None:
        micro_img = _upsert_packed_image(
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
        micro_nmap.inputs["Strength"].default_value = 0.35
        micro_nmap.location = (-200, -600)
        links.new(m_col_sock, micro_nmap.inputs["Color"])
        micro_normal_socket = micro_nmap.outputs["Normal"]

    if macro_normal_socket is not None and micro_normal_socket is not None:
        geo_n = nodes.new("ShaderNodeNewGeometry")
        geo_n.location = (-200, -240)
        layered_group = _ensure_layered_normals_group(LAYERED_NORMALS_GROUP_NAME)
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

    # Displacement16 (optional SubD micro-displacement)
    disp_data = textures.get("displacement_u16")
    if disp_data is not None:
        disp_img = _upsert_packed_image(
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
        displacement_mode = "displacement_16"
    else:
        displacement_mode = "none"

    # Assign managed material without disturbing unrelated slots.
    if len(stocking_obj.data.materials) == 0:
        stocking_obj.data.materials.append(mat)
    else:
        stocking_obj.data.materials[0] = mat
    stocking_obj.reachin_stockings.material_name = mat.name

    capabilities = {
        "optics_mode": optics_mode,
        "tangent_mode": tangent_mode,
        "normal_mode": normal_mode,
        "normal_convention": "direct_x_flipped_to_opengl" if normal_is_dx else "open_g_l",
        "displacement_mode": displacement_mode,
        "micro_normal_scale": list(micro_normal_scale),
        "fresnel_beta": fresnel_beta,
        "unsupported_or_approximated": UNSUPPORTED_OR_APPROXIMATED,
        "texture_resolution": int(asset_info.get("texture_resolution", 0)),
    }
    mat["reachin_optics_capabilities"] = json.dumps(capabilities)
    summary = (
        f"{optics_mode} · {tangent_mode} · {normal_mode} "
        f"· approx={len(UNSUPPORTED_OR_APPROXIMATED)}"
    )
    return summary, capabilities


def on_stocking_generated(
    stocking_obj: bpy.types.Object,
    material_data: dict[str, Any],
    asset_info: dict[str, int],
    textures: dict[str, Any] | None = None,
    has_tangents: bool = True,
    normal_is_dx: bool = True,
    micro_normal_scale: tuple[float, float, float] = (6.0, 6.0, 1.0),
) -> tuple[str, dict[str, Any]]:
    """Hook invoked after native stocking geometry is created or rebuilt."""
    return build_or_update_stocking_material(
        stocking_obj=stocking_obj,
        material_data=material_data,
        asset_info=asset_info,
        textures=textures,
        has_tangents=has_tangents,
        normal_is_dx=normal_is_dx,
        micro_normal_scale=micro_normal_scale,
    )
