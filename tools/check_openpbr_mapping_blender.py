"""Probe the production Blender graph for #99; no engine-level BRDF claim.

  blender -b --factory-startup -t 1 --python-exit-code 1 \
    -P tools/check_openpbr_mapping_blender.py

Reports native inputs, links and actual packed texture channels as JSON to stdout.
Uses synthetic ABI-shaped data to isolate the adapter (does not load a DLL).
"""
from __future__ import annotations

import json
import math
from pathlib import Path
import sys

import bpy

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "plugins" / "blender"))
import reachin_stockings  # noqa: E402
from reachin_stockings.materials import on_stocking_generated  # noqa: E402

SOCKETS = (
    "Roughness", "Metallic", "IOR", "Specular IOR Level", "Specular Tint",
    "Coat Weight", "Coat Roughness", "Coat IOR", "Coat Tint", "Sheen Weight",
    "Sheen Roughness", "Sheen Tint", "Anisotropic", "Anisotropic Rotation",
    "Tangent", "Diffuse Roughness", "Alpha", "Thin Wall", "Transmission Weight",
)
VALUES = {
    "specular_roughness": 0.31, "specular_ior": 1.43, "specular_weight": 1.0,
    "specular_color": [1.0, 1.0, 1.0], "coat_weight": 0.18,
    "coat_roughness": 0.29, "coat_ior": 1.51, "coat_color": [0.4, 0.5, 0.6],
    "coat_darkening": 0.24, "coat_roughness_anisotropy": 0.36,
    "fuzz_weight": 0.17, "fuzz_roughness": 0.58, "fuzz_color": [0.5, 0.6, 0.7],
    "specular_roughness_anisotropy": 0.47, "base_diffuse_roughness": 0.39,
    "geometry_opacity": 0.27, "stocking_ext": {"fresnel_beta": 1.05},
}
# Lower and higher nontrivial inputs include zero controls without relying on
# the default Principled values. Socket None means deliberately ignored.
SCANS = (
    ("specular_roughness", "Roughness", (0.0, 0.79)),
    ("specular_ior", "IOR", (1.1, 1.62)),
    ("specular_weight", "Specular IOR Level", (0.0, 0.83)),
    ("specular_color", "Specular Tint", ([0.0, 0.23, 0.55], [0.8, 0.6, 0.4])),
    ("coat_weight", "Coat Weight", (0.0, 0.78)),
    ("coat_roughness", "Coat Roughness", (0.0, 0.76)),
    ("coat_ior", "Coat IOR", (1.2, 1.67)),
    ("coat_color", "Coat Tint", ([0.1, 0.3, 0.4], [0.8, 0.6, 0.4])),
    ("coat_darkening", None, (0.0, 0.84)),
    ("coat_roughness_anisotropy", None, (0.0, 0.83)),
    ("fuzz_weight", "Sheen Weight", (0.0, 0.77)),
    ("fuzz_roughness", "Sheen Roughness", (0.0, 0.73)),
    ("fuzz_color", "Sheen Tint", ([0.1, 0.3, 0.4], [0.8, 0.6, 0.4])),
    ("specular_roughness_anisotropy", "Anisotropic", (0.0, 0.72)),
    ("base_diffuse_roughness", "Diffuse Roughness", (0.0, 0.69)),
    ("geometry_opacity", "Alpha", (0.0, 0.75)),
)


def bytes_texture(pixel, size=2, color_space=0):
    return {
        "width": size, "height": size, "channels": len(pixel),
        "color_space": color_space, "bytes": bytes(pixel) * size**2,
    }


def close(actual, expected):
    if isinstance(expected, (tuple, list)):
        return (
            isinstance(actual, (tuple, list)) and len(actual) == len(expected)
            and all(close(a, b) for a, b in zip(actual, expected))
        )
    return isinstance(actual, (float, int)) and math.isclose(actual, expected, abs_tol=1e-6)


def graph(case, values, *, textures=None, info=None, tangents=True):
    mesh = bpy.data.meshes.new(f"{case}-mesh")
    mesh.from_pydata([(0, 0, 0), (1, 0, 0), (0, 1, 0)], [], [(0, 1, 2)])
    uv = mesh.uv_layers.new(name="UVMap")
    for loop, position in zip(uv.data, ((0, 0), (1, 0), (0, 1))):
        loop.uv = position
    obj = bpy.data.objects.new(case, mesh)
    _, caps = on_stocking_generated(obj, values, info or {}, textures, has_tangents=tangents)
    tree = obj.data.materials[0].node_tree
    bsdf = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    sockets = {}
    for name in SOCKETS:
        if name not in bsdf.inputs:
            sockets[name] = {"mode": "missing"}
            continue
        socket = bsdf.inputs[name]
        value = socket.default_value
        value = list(value) if not isinstance(value, (int, float, bool)) else value
        data = {"mode": "linked" if socket.is_linked else "constant", "stored_default": value}
        if socket.is_linked:
            link = socket.links[0]
            data["upstream"] = [link.from_node.bl_idname, link.from_socket.name]
        sockets[name] = data
    return sockets, caps, tree


def require_link(sockets, name, node_type, output):
    assert sockets[name]["mode"] == "linked", (name, sockets[name])
    assert sockets[name]["upstream"] == [node_type, output], (name, sockets[name])


def probe():
    reachin_stockings.register()
    known, _, _ = graph("known", VALUES)
    missing, _, _ = graph("missing_fields", {})
    assert close(missing["Roughness"]["stored_default"], 0.35)
    assert close(missing["Coat Roughness"]["stored_default"], 0.25)
    assert close(missing["Sheen Roughness"]["stored_default"], 0.55)
    assert close(missing["Alpha"]["stored_default"], 1.0)
    assert known["Specular IOR Level"]["mode"] == "constant"
    assert close(known["Specular IOR Level"]["stored_default"], 0.5)
    require_link(known, "Tangent", "ShaderNodeTangent", "Tangent")
    # Blender 5.3 is the supported native host. Do not accept a missing socket.
    assert bpy.app.version >= (5, 3, 0)
    assert known["Diffuse Roughness"]["mode"] == "constant"
    assert close(known["Diffuse Roughness"]["stored_default"], VALUES["base_diffuse_roughness"])
    assert known["Thin Wall"] == {"mode": "constant", "stored_default": True}
    assert known["Transmission Weight"] == {"mode": "constant", "stored_default": 0.0}
    scans = {}
    for field, target, values in SCANS:
        cases = []
        for value in values:
            sockets, _, _ = graph(f"scan_{field}", {**VALUES, field: value})
            changes = [name for name in SOCKETS if sockets[name] != known[name]]
            if target is None:
                assert not changes, (field, changes)
                cases.append({"input": value, "result": "no_socket_delta"})
            else:
                expected = [*value, 1.0] if isinstance(value, list) else value
                if field == "specular_weight":
                    # Native Principled IOR Level is half the shared gain.
                    expected = 0.5 * value
                assert changes == [target], (field, target, changes)
                assert sockets[target]["mode"] == "constant", (field, sockets[target])
                assert close(sockets[target]["stored_default"], expected), (field, sockets[target])
                cases.append({"input": value, "result": "mapped_socket", "effective": sockets[target]})
        scans[field] = {"target": target, "samples": cases}

    texture_cases = []
    for channel, roughness in ((203, 0.0), (0, 0.79)):
        sockets, _, tree = graph(
            f"orm_{channel}", {**VALUES, "specular_roughness": roughness},
            textures={"orm": bytes_texture((59, channel, 127, 255))},
        )
        require_link(sockets, "Roughness", "ShaderNodeSeparateColor", "Green")
        require_link(sockets, "Metallic", "ShaderNodeSeparateColor", "Blue")
        separate = next(n for n in tree.nodes if n.bl_idname == "ShaderNodeSeparateColor")
        tex = separate.inputs[0].links[0].from_node
        assert tex.bl_idname == "ShaderNodeTexImage"
        assert tex.image.colorspace_settings.name == "Non-Color" and tex.image.packed_file
        actual = tuple(tex.image.pixels[:4])
        assert close(actual, [59 / 255, channel / 255, 127 / 255, 1.0]), actual
        texture_cases.append({"texture_rgba": actual, "roughness_uniform": roughness,
                              "roughness_link": sockets["Roughness"]})

    sockets, caps, _ = graph("no_tangents", VALUES, tangents=False)
    assert sockets["Tangent"]["mode"] == "constant"
    assert close(sockets["Anisotropic"]["stored_default"], 0.0)
    assert caps["tangent_mode"] == "isotropic_fallback_no_tangents"
    no_tangent_mode = caps["tangent_mode"]

    base = bytes_texture((171, 141, 103, 83), color_space=1)
    optics = bytes_texture((163, 77, 20), size=256)
    info = {"result_flags": 1, "texture_resolution": 256,
            "optics_v1_width": 256, "optics_v1_height": 256}
    alpha_cases = []
    for case, textures, info_, expected in (
        ("valid", {"base_color": base, "optics_v1": optics}, info, "optics_v1"),
        ("valid_without_base", {"optics_v1": optics}, info, "optics_v1"),
        ("invalid_metadata", {"base_color": base, "optics_v1": optics},
         {**info, "optics_v1_width": 512}, "static_alpha_fallback"),
        ("no_optics", {"base_color": base}, {}, "static_alpha_fallback"),
        ("no_textures", {}, {}, "scalar_opacity_fallback"),
    ):
        sockets, caps, tree = graph(case, VALUES, textures=textures, info=info_)
        assert caps["optics_mode"] == expected, (case, caps["optics_mode"])
        if expected == "optics_v1":
            require_link(sockets, "Alpha", "ShaderNodeGroup", "Opacity")
            group = next(n for n in tree.nodes if n.label.startswith("Reachin Optics V1 ("))
            baked = group.inputs["Baked Alpha"]
            if "base_color" in textures:
                assert baked.is_linked and baked.links[0].from_socket.name == "Alpha"
            else:
                assert not baked.is_linked and close(baked.default_value, 0.27)
        elif expected == "static_alpha_fallback":
            require_link(sockets, "Alpha", "ShaderNodeTexImage", "Alpha")
        else:
            assert sockets["Alpha"]["mode"] == "constant"
            assert close(sockets["Alpha"]["stored_default"], 0.27)
        alpha_cases.append({"case": case, "result": caps["optics_mode"], "alpha": sockets["Alpha"]})
    # The geometry flag changes only the host Thin Wall boolean. Alpha
    # still connects to the same Optics V1 node; no second transmission path.
    thin_wall_cases = []
    for thin in (True, False):
        sockets, caps, _ = graph(
            f"thin_wall_{thin}", {**VALUES, "geometry_thin_walled": thin},
            textures={"base_color": base, "optics_v1": optics}, info=info,
        )
        assert sockets["Thin Wall"]["mode"] == "constant"
        assert sockets["Thin Wall"]["stored_default"] is thin
        assert sockets["Transmission Weight"] == {"mode": "constant", "stored_default": 0.0}
        require_link(sockets, "Alpha", "ShaderNodeGroup", "Opacity")
        assert caps["optics_mode"] == "optics_v1"
        thin_wall_cases.append(sockets)
    assert [name for name in SOCKETS if thin_wall_cases[0][name] != thin_wall_cases[1][name]] == ["Thin Wall"]
    assert len(scans) == 16 and all(len(scan["samples"]) == 2 for scan in scans.values())
    assert len(texture_cases) == 2 and len(alpha_cases) == 5
    return {
        "schema": "reachin-openpbr-blender-graph-v1", "version": bpy.app.version_string,
        "evidence": "native_graph_and_packed_input_readback_not_brdf_or_abi",
        "fixture": "synthetic triangle and ABI-shaped scalar/texture data",
        "default_receipt": missing, "single_field_scans": scans,
        "orm_precedence": texture_cases, "optics_precedence": alpha_cases,
        "no_tangents": no_tangent_mode, "thin_wall_cases": thin_wall_cases,
    }


if __name__ == "__main__":
    print("REACHIN_OPENPBR_GRAPH " + json.dumps(probe(), allow_nan=False, sort_keys=True))
