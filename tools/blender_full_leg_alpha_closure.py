"""Blender-only graph for the diagnostic direct Alpha closure, never production."""

import bpy


CLOSURE_MATERIAL_NAMES = {
    "legacy": "Reachin C isolated Alpha legacy",
    "refreshed": "Reachin C isolated Alpha refreshed",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def shader_and_output(material):
    tree = material.node_tree
    shader, = [n for n in tree.nodes if n.type == "BSDF_PRINCIPLED"]
    output, = [n for n in tree.nodes if n.type == "OUTPUT_MATERIAL"]
    link, = shader.inputs["Alpha"].links
    require(link.from_node.type == "GROUP" and link.from_socket.name == "Opacity",
            "expected the production managed optical Alpha group")
    return shader, output, link.from_socket


def link_keys(tree):
    return {(link.from_node.name, link.from_socket.identifier,
             link.to_node.name, link.to_socket.identifier) for link in tree.links}


def socket_value(socket):
    if not hasattr(socket, "default_value"):
        return None
    value = socket.default_value
    try:
        return tuple(value)
    except TypeError:
        return value


def check_isolated_closure(source, isolated, name):
    """Require the copied native Alpha graph, with only the output closure changed."""
    require(isolated != source and isolated.name == name and isolated.use_fake_user,
            "isolated closure identity missing")
    original, output, alpha = shader_and_output(source)
    duplicate, copied_output, copied_alpha = shader_and_output(isolated)
    require(output.inputs["Surface"].links[0].from_node == original,
            "production Principled surface was modified")
    old, new = source.node_tree, isolated.node_tree
    require(alpha.node.node_tree == copied_alpha.node.node_tree
            and alpha.node.name == copied_alpha.node.name,
            "isolated closure does not share the actual native Alpha group")
    require({n.name for n in old.nodes} <= {n.name for n in new.nodes}, "copied material lost original nodes")
    for before in old.nodes:
        after = new.nodes[before.name]
        require(before.bl_idname == after.bl_idname
                and [socket_value(s) for s in before.inputs] == [socket_value(s) for s in after.inputs],
                f"copied Alpha graph input changed: {before.name}")
        for property_name in ("image", "node_tree", "uv_map", "operation", "vector_type", "space", "extension", "interpolation"):
            if hasattr(before, property_name):
                require(getattr(before, property_name) == getattr(after, property_name),
                        f"copied Alpha graph property changed: {before.name}/{property_name}")
    extra = [n for n in new.nodes if n.name not in old.nodes]
    require(len(extra) == 3 and {n.type for n in extra} == {"BSDF_TRANSPARENT", "BSDF_DIFFUSE", "MIX_SHADER"},
            "unexpected isolated shader nodes")
    pore, = [n for n in extra if n.type == "BSDF_TRANSPARENT"]
    opaque, = [n for n in extra if n.type == "BSDF_DIFFUSE"]
    mix, = [n for n in extra if n.type == "MIX_SHADER"]
    require(tuple(pore.inputs["Color"].default_value) == (1, 1, 1, 1)
            and tuple(opaque.inputs["Color"].default_value) == (0, 0, 0, 1)
            and not pore.inputs["Color"].is_linked and not opaque.inputs["Color"].is_linked,
            "isolated closure is not white pore / black opaque")
    expected = link_keys(old)
    expected.remove((original.name, output.inputs["Surface"].links[0].from_socket.identifier,
                     output.name, output.inputs["Surface"].identifier))
    expected |= {
        (copied_alpha.node.name, copied_alpha.identifier, mix.name, mix.inputs[0].identifier),
        (pore.name, pore.outputs[0].identifier, mix.name, mix.inputs[1].identifier),
        (opaque.name, opaque.outputs[0].identifier, mix.name, mix.inputs[2].identifier),
        (mix.name, mix.outputs[0].identifier, copied_output.name, copied_output.inputs["Surface"].identifier),
    }
    require(link_keys(new) == expected, "isolated closure has unexpected or missing graph links")
    return True


def make_isolated_closure(material, name):
    require(bpy.data.materials.get(name) is None, "isolated closure name collision")
    isolated = material.copy()
    isolated.name = name
    isolated.use_fake_user = True
    tree = isolated.node_tree
    _, output, alpha = shader_and_output(isolated)
    pore = tree.nodes.new("ShaderNodeBsdfTransparent")
    pore.inputs["Color"].default_value = (1, 1, 1, 1)
    opaque = tree.nodes.new("ShaderNodeBsdfDiffuse")
    opaque.inputs["Color"].default_value = (0, 0, 0, 1)
    mix = tree.nodes.new("ShaderNodeMixShader")
    tree.links.new(alpha, mix.inputs[0])
    tree.links.new(pore.outputs[0], mix.inputs[1])
    tree.links.new(opaque.outputs[0], mix.inputs[2])
    tree.links.new(mix.outputs[0], output.inputs["Surface"])
    check_isolated_closure(material, isolated, name)
    return isolated
