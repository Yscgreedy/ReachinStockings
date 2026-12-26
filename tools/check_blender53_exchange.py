"""Structural inventory of a Reachin engineering package, not a host renderer.

Checks the currently delivered GLB standard material + private V1 payload and
the emitted MaterialX 1.39 graph, without conflating data presence with a
consuming Blender, USD or another DCC's native shader. The existing #70 reader
and Khronos Validator remain the authoritative full GLB validation.
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
import struct
import xml.etree.ElementTree as ET

MAX_GLB_BYTES = 128 * 1024 * 1024


def require(condition, message):
    if not condition:
        raise ValueError(message)


def number(value):
    return type(value) in (float, int) and math.isfinite(value)


def equal_float(a, b):
    return number(a) and number(b) and abs(a - b) <= 1e-6


def same_surface(a, b):
    """Serialization may spell the same f32 differently in nested JSON."""
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same_surface(a[k], b[k]) for k in a)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same_surface(x, y) for x, y in zip(a, b))
    if number(a) and number(b):
        try:
            return struct.pack("<f", a) == struct.pack("<f", b)
        except OverflowError:
            return False
    return type(a) is type(b) and a == b


def unpack_glb(raw):
    require(28 <= len(raw) <= MAX_GLB_BYTES, "invalid GLB size")
    magic, version, length, json_size, chunk_type = struct.unpack_from("<4sIII4s", raw)
    require((magic, version, length, chunk_type) == (b"glTF", 2, len(raw), b"JSON"),
            "invalid GLB header")
    end = 20 + json_size
    require(json_size % 4 == 0 and end + 8 <= len(raw), "invalid GLB JSON chunk")
    bin_size, bin_type = struct.unpack_from("<I4s", raw, end)
    require(bin_type == b"BIN\0" and bin_size % 4 == 0 and end + 8 + bin_size == len(raw),
            "invalid GLB BIN chunk")
    return json.loads(raw[20:end]), raw[end + 8:]


def glb_inventory(doc, binary, surface, manifest):
    mats = doc["materials"]
    pairs = [(i, m, m.get("extras", {}).get("reachin_stockings"))
             for i, m in enumerate(mats)
             if m.get("extras", {}).get("reachin_stockings", {}).get("role") == "stocking"]
    require(len(pairs) == 1, "expected exactly one stocking V1 material")
    material_index, mat, extra = pairs[0]
    require(extra["schema_version"] == 1 and type(extra["schema_version"]) is int,
            "unexpected V1 material schema")
    require(same_surface(extra["openpbr_surface"], surface),
            "embedded OpenPBR differs from external material JSON")
    require(any(p.get("material") == material_index for mesh in doc["meshes"]
                for p in mesh["primitives"]), "stocking material not bound to any primitive")

    pbr = mat["pbrMetallicRoughness"]
    bindings = extra["texture_bindings"]
    standard_indices = {
        "base_color": pbr["baseColorTexture"]["index"],
        "normal": mat["normalTexture"]["index"],
        "orm": pbr["metallicRoughnessTexture"]["index"],
    }
    require(mat["occlusionTexture"]["index"] == standard_indices["orm"], "ORM occlusion differs")
    require(equal_float(pbr["roughnessFactor"], 1.0), "ORM roughness factor changed")
    require(equal_float(pbr["metallicFactor"], surface["base_metalness"]), "glTF metalness mismatch")
    require(mat["alphaMode"] == "BLEND" and mat["doubleSided"] is True,
            "standard transparent two-sided policy changed")
    require(all(bindings[k]["texture"] == index for k, index in standard_indices.items()),
            "V1 standard texture indices differ")
    want = {"base_color", "normal", "orm", "micro_normal"}
    mode = extra["stocking_optics"]["mode"]
    require(mode in ("v1", "static_alpha_only"), "unexpected V1 optics mode")
    require((mode == "v1") == ("optics" in manifest), "manifest and V1 optics differ")
    if mode == "v1":
        want.add("optics")
    require(set(bindings) == want, "V1 texture bindings changed; update inventory deliberately")
    for name, binding in bindings.items():
        require(type(binding["texture"]) is int and binding["texture"] >= 0 and
                binding["tex_coord"] == 0, "invalid V1 texture binding")
        expected = "srgb_rgb_linear_alpha" if name == "base_color" else "linear"
        require(binding["transfer"] == expected, "V1 texture transfer mismatch")
        require(binding["texture"] < len(doc["textures"]), "invalid V1 texture index")
        tex = doc["textures"][binding["texture"]]
        source = tex["source"]
        require(type(source) is int and 0 <= source < len(doc["images"]), "invalid image index")
        img = doc["images"][source]
        require(img["mimeType"] == "image/png" and "uri" not in img, "not an internal PNG")
        view_index = img["bufferView"]
        require(type(view_index) is int and 0 <= view_index < len(doc["bufferViews"]), "invalid image view index")
        view = doc["bufferViews"][view_index]
        start, length = view.get("byteOffset", 0), view["byteLength"]
        require(type(start) is int and type(length) is int and
                view["buffer"] == 0 and 0 <= start < start + length <= len(binary),
                "invalid image view bounds")
        require(binary[start:start + 8] == b"\x89PNG\r\n\x1a\n", "bad internal PNG signature")
    normals = extra["normals"]
    convention = manifest["normal_convention"]
    require(convention in ("direct_x", "open_g_l"), "unknown file normal convention")
    require(normals["macro_y"] == "positive" and
            normals["micro_y"] == ("negative" if convention == "direct_x" else "positive"),
            "V1 normal conventions differ from manifest")

    ext = mat["extensions"]
    sheen = ext["KHR_materials_sheen"]
    clearcoat = ext["KHR_materials_clearcoat"]
    aniso = ext["KHR_materials_anisotropy"]
    sheen_mode = manifest.get("glb_sheen_mapping", {}).get("mode", "legacy_tint")
    require(sheen_mode in ("legacy_tint", "weighted_fuzz_color"), "unknown glTF sheen mapping")
    gain = surface["fuzz_weight"] if sheen_mode == "weighted_fuzz_color" else 1.0
    expected_sheen = [c * gain for c in surface["fuzz_color"]]
    require(len(sheen["sheenColorFactor"]) == 3 and all(
        equal_float(a, b) for a, b in zip(sheen["sheenColorFactor"], expected_sheen)
    ), "glTF sheen color mismatch")
    for actual, expected in (
        (sheen["sheenRoughnessFactor"], surface["fuzz_roughness"]),
        (clearcoat["clearcoatFactor"], surface["coat_weight"]),
        (clearcoat["clearcoatRoughnessFactor"], surface["coat_roughness"]),
        (aniso["anisotropyStrength"], surface["specular_roughness_anisotropy"]),
        (aniso["anisotropyRotation"], math.pi / 2.0),
    ):
        require(equal_float(actual, expected), "glTF standard scalar mismatch")
    material_extensions = {"KHR_materials_sheen", "KHR_materials_clearcoat", "KHR_materials_anisotropy"}
    if surface["specular_weight"] != 1.0:
        material_extensions.add("KHR_materials_specular")
        require(equal_float(ext["KHR_materials_specular"]["specularFactor"],
                            surface["specular_weight"]), "glTF specular weight mismatch")
    require(set(ext) == material_extensions and material_extensions <= set(doc["extensionsUsed"]),
            "standard stocking material extension inventory changed")
    return {
        "standard_gltf": {
            "texture_indices": standard_indices, "opacity": "baked_base_color_alpha",
            "roughness": "ORM.G", "metalness": "ORM.B_times_metallicFactor",
            "specular": "KHR_specularFactor_when_nondefault; default_gltf_IOR",
            "sheen": sheen_mode, "coat": "KHR_clearcoat_weight_and_roughness",
            "anisotropy": {"strength": aniso["anisotropyStrength"], "rotation_radians": aniso["anisotropyRotation"]},
            "not_encoded_as_standard_stocking_inputs": [
                "authored_specular_ior", "specular_color", "base_diffuse_roughness",
                "coat_color", "coat_ior", "coat_darkening", "coat_roughness_anisotropy",
                "geometry_thin_walled", "Optics_V1", "micro_normal", "knit_axis",
            ],
        },
        "private_v1": {
            "surface_matches_sidecar": True,
            "optics_mode": mode,
            "texture_bindings": sorted(bindings),
            "normals": normals,
            "direction_basis": extra["direction_basis"],
            "blender_native_consumer": False,
            "note": "payload present and structurally checked, not a native shader or full #70 decoder proof",
        },
    }


def materialx_inventory(root, surface, manifest, package):
    require(root.tag == "materialx" and root.attrib["version"] == "1.39" and
            root.attrib["colorspace"] == "lin_rec709", "unexpected MaterialX version or space")
    shader = root.find("open_pbr_surface[@name='SR_Stocking_OpenPBR']")
    graph = root.find("nodegraph[@name='NG_ReachinStocking']")
    require(shader is not None and graph is not None, "missing stocking graph")
    nodes = {n.attrib["name"]: n for n in shader.findall("input")}
    require(len(nodes) == len(shader.findall("input")), "duplicate MaterialX shader input")
    scalars = {
        "base_weight", "base_diffuse_roughness", "specular_weight",
        "specular_roughness_anisotropy", "specular_ior", "coat_weight",
        "coat_roughness", "coat_darkening", "fuzz_weight", "fuzz_roughness",
    }
    links = {
        "base_color": "out_color", "specular_roughness": "out_roughness",
        "geometry_opacity": "out_opacity", "geometry_normal": "out_normal",
    }
    require(set(nodes) == scalars | set(links) | {"fuzz_color", "geometry_thin_walled"},
            "MaterialX stocking input inventory changed; update audit explicitly")
    for name in scalars:
        node = nodes[name]
        value = float(node.attrib["value"])
        # MaterialX emitter rounds authored constants to three decimals.
        require(node.attrib["type"] == "float" and math.isfinite(value) and
                abs(value - surface[name]) <= 0.000501, f"MaterialX scalar mismatch: {name}")
    tint = [float(x) for x in nodes["fuzz_color"].attrib["value"].split(",")]
    require(nodes["fuzz_color"].attrib.get("type") == "color3" and len(tint) == 3 and
            all(math.isfinite(x) and abs(x-y) <= 0.000501
                                   for x, y in zip(tint, surface["fuzz_color"])),
            "MaterialX fuzz tint mismatch")
    require(nodes["geometry_thin_walled"].attrib.get("type") == "boolean" and
            nodes["geometry_thin_walled"].attrib["value"] == str(surface["geometry_thin_walled"]).lower(),
            "MaterialX Thin Wall mismatch")
    link_types = {"base_color": "color3", "specular_roughness": "float",
                  "geometry_opacity": "float", "geometry_normal": "vector3"}
    for name, output in links.items():
        require(nodes[name].attrib.get("type") == link_types[name] and
                nodes[name].attrib.get("nodegraph") == "NG_ReachinStocking" and
                nodes[name].attrib.get("output") == output and graph.find(f"output[@name='{output}']") is not None,
                f"MaterialX graph link mismatch: {name}")

    expected_images = {
        "img_base_color": ("textures/BaseColor.png", "srgb_texture"),
        "img_dsa": ("textures/DenierStretchAlpha.png", "Raw"),
        "img_normal": ("textures/Normal.png", "Raw"),
        "img_orm": ("textures/ORM.png", "Raw"),
        "img_displacement16": ("textures/Displacement16.png", "Raw"),
    }
    require({img.attrib["name"] for img in graph.findall("image")} == set(expected_images),
            "MaterialX image inventory changed")
    for name, (path, colorspace) in expected_images.items():
        image = graph.find(f"image[@name='{name}']/input[@name='file']")
        require(image is not None and image.attrib.get("value") == path and
                image.attrib.get("colorspace") == colorspace and (package / path).is_file(),
                f"MaterialX image file/space mismatch: {name}")
    require(graph.find("normalmap[@name='nm_stocking']/input[@name='in']").attrib.get("nodename") == "img_normal",
            "MaterialX normal input path changed")
    require(graph.find("output[@name='out_opacity']").attrib.get("nodename") == "sep_dsa" and
            graph.find("output[@name='out_opacity']").attrib.get("output") == "outa",
            "MaterialX DSA alpha path changed")
    displacement = root.find("displacement[@name='DISP_Stocking_SubD']/input[@name='displacement']")
    material = root.find("surfacematerial[@name='MI_Stocking_OpenPBR']")
    require(displacement is not None and displacement.attrib.get("nodegraph") == "NG_ReachinStocking" and
            displacement.attrib.get("output") == "out_displacement" and material is not None and
            material.find("input[@name='surfaceshader']").attrib.get("nodename") == "SR_Stocking_OpenPBR" and
            material.find("input[@name='displacementshader']").attrib.get("nodename") == "DISP_Stocking_SubD",
            "MaterialX displacement or surface material binding changed")
    unused = ["out_ao", "out_metalness"]
    require(all(graph.find(f"output[@name='{n}']") is not None and n not in links.values() for n in unused),
            "MaterialX unused graph output inventory changed")
    return {
        "present_stocking_inputs": sorted(nodes),
        "image_paths": expected_images,
        "opacity": "static_DenierStretchAlpha.A; no_angular_Optics_V1",
        "normal": "macro_Normal.png_directly_to_normalmap",
        "normal_convention_risk": (
            "DirectX_negative_Y_no_explicit_conversion_in_emitted_graph"
            if manifest["normal_convention"] == "direct_x" else
            "OpenGL_positive_Y_no_conversion_needed"
        ),
        "unconsumed_graph_outputs": unused,
        "missing_stocking_inputs": [
            "base_metalness", "specular_color", "coat_color", "coat_ior", "coat_roughness_anisotropy",
        ],
        "not_encoded": ["Optics_V1", "micro_normal", "knit_axis", "full_stocking_ext"],
        "displacement": "separate_displacementshader; actual_host_evaluation_not_verified",
        "note": "XML structure and values only; no MaterialX library or target shader compilation",
    }


def audit(package):
    surface = json.loads((package / "openpbr_material.json").read_text(encoding="utf-8"))
    manifest = json.loads((package / "manifest.json").read_text(encoding="utf-8"))
    glb = package / "stocking_lod0.glb"
    require(glb.stat().st_size <= MAX_GLB_BYTES, "GLB exceeds inventory bound")
    doc, binary = unpack_glb(glb.read_bytes())
    usd_names = sorted(p.relative_to(package).as_posix() for p in package.rglob("*")
                       if p.is_file() and p.suffix.lower() in (".usd", ".usda", ".usdc", ".usdz"))
    require(not usd_names, "a USD delivery was added; audit it explicitly")
    return {
        "schema": "reachin-blender53-exchange-inventory.v1",
        "scope": "one actual exported stocking LOD0 package; structural, not roundtrip or native render",
        "glb": glb_inventory(doc, binary, surface, manifest),
        "materialx": materialx_inventory(ET.parse(package / "stocking.mtlx").getroot(),
                                         surface, manifest, package),
        "usd": {"delivered_files": usd_names, "support": "not_emitted; external bridge not verified"},
        "blender": {"sidecar_script_present": (package / "import_blender.py").is_file(),
                    "native_plugin": "separate_C_ABI_consumer",
                    "standard_import": "private_payload_not_rebuilt_into_shader"},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    out = audit(args.package)
    require(out["blender"]["sidecar_script_present"], "missing Blender sidecar importer")
    print("BLENDER53_EXCHANGE_INVENTORY_PASS " + json.dumps(out, allow_nan=False, sort_keys=True))


if __name__ == "__main__":
    main()
