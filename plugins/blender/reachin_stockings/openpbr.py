"""Opt-in Cycles surface for Blender 5.4. No edits to existing materials."""

import bpy

from .color_space import core_rgba_to_scene_linear
from .engine_capabilities import _read_socket

NODE = "ShaderNodeBsdfOpenPBR"
# Destinations shared with the texture, normal and knit-axis builders.
CHANNELS = {
    "Base Color": "Base Color", "Roughness": "Specular Roughness",
    "Metallic": "Base Metalness", "Alpha": "Geometry Opacity",
    "Normal": "Geometry Normal", "Tangent": "Geometry Tangent",
    "Anisotropic": "Specular Roughness Anisotropy",
}
FIELDS = (
    "Base Weight", "Base Color", "Base Diffuse Roughness", "Base Metalness",
    "Specular Weight", "Specular Color", "Specular Roughness",
    "Specular Roughness Anisotropy", "Specular IOR",
    "Coat Weight", "Coat Color", "Coat Roughness", "Coat Roughness Anisotropy",
    "Coat IOR", "Coat Darkening", "Fuzz Weight", "Fuzz Color", "Fuzz Roughness",
    "Geometry Thin Walled", "Geometry Opacity",
)
REQUIRED = FIELDS + ("Geometry Normal", "Geometry Tangent", "Geometry Coat Tangent",
                     "Geometry Coat Normal", "Transmission Weight", "Subsurface Weight")


def create_surface(nodes, data, has_tangents):
    if bpy.app.version[:2] != (5, 4) or bpy.context.scene.render.engine != "CYCLES":
        raise RuntimeError("Experimental OpenPBR requires Blender 5.4 Cycles. Select Principled to rebuild.")
    if not hasattr(bpy.types, NODE):
        raise RuntimeError("This Blender build lacks the standalone OpenPBR node")
    node = nodes.new(NODE)
    missing = [name for name in REQUIRED if name not in node.inputs]
    if missing or "BSDF" not in node.outputs:
        raise RuntimeError(f"Incompatible OpenPBR sockets: {missing or ['BSDF']}")
    for name in FIELDS:
        field = name.lower().replace(" ", "_")
        if field not in data:
            continue
        value = data[field]
        if name.endswith(" Color"):
            value = core_rgba_to_scene_linear(value)
        node.inputs[name].default_value = value
    if not has_tangents:
        node.inputs["Coat Roughness Anisotropy"].default_value = 0.0
    # Optics V1 already accounts for the open area and angular coverage.
    node.inputs["Transmission Weight"].default_value = 0.0
    node.inputs["Subsurface Weight"].default_value = 0.0
    return node, {channel: node.inputs[name] for channel, name in CHANNELS.items()}


def finish_surface(tree, node):
    for channel in ("Normal", "Tangent"):
        source = node.inputs["Geometry " + channel]
        if source.is_linked:
            tree.links.new(source.links[0].from_socket, node.inputs["Geometry Coat " + channel])
    return {
        "node": NODE, "host_version": list(bpy.app.version),
        "build_hash": bpy.app.build_hash.decode("ascii", errors="replace"),
        "active_engine": bpy.context.scene.render.engine,
        "assessment": "experimental_graph_readback_only",
        "inputs": {name: _read_socket(node.inputs[name]) for name in REQUIRED},
    }
