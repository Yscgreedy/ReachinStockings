"""Shared native and managed Blender shader for a filtered UV knit line field."""

import bpy


def link_knit_axis(tree, axis_image, vector, uv_tangent, bsdf, uv_map, *, inputs=None):
    """Filter double-angle moments and transform the UV axis in Blender's Mikk frame."""
    if inputs is None:
        inputs = bsdf.inputs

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
        normal_map.uv_map = uv_map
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
    image.image = axis_image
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
    link(world_axis, inputs["Tangent"])
    if "Anisotropic Rotation" in inputs:
        inputs["Anisotropic Rotation"].default_value = 0.0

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
                         amount, inputs["Anisotropic"].default_value)
    strength.node.use_clamp = True
    link(strength, inputs["Anisotropic"])
