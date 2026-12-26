"""Portable negative controls for the structural exchange inventory.

The fixture contains only a PNG signature because decoding is deliberately the
responsibility of the existing #70 reader and Khronos validator. CI also runs
the inventory against a real generated CLI package.
"""
from __future__ import annotations

import copy
import json
from pathlib import Path
import struct
import tempfile
import unittest
import xml.etree.ElementTree as ET

from check_blender53_exchange import (
    audit, glb_inventory, materialx_inventory, same_surface, unpack_glb,
)

SURFACE = {
    "base_weight": 1.0, "base_color": [0.12, 0.16, 0.2],
    "base_diffuse_roughness": 0.33, "base_metalness": 0.0,
    "specular_weight": 0.4, "specular_color": [1.0, 1.0, 1.0],
    "specular_roughness": 0.31, "specular_roughness_anisotropy": 0.61, "specular_ior": 1.53,
    "coat_weight": 0.15, "coat_color": [1.0, 1.0, 1.0], "coat_roughness": 0.27,
    "coat_roughness_anisotropy": 0.35, "coat_ior": 1.50, "coat_darkening": 0.08,
    "fuzz_weight": 0.2, "fuzz_color": [0.7, 0.8, 0.9], "fuzz_roughness": 0.58,
    "geometry_thin_walled": True, "geometry_opacity": 0.5,
    "stocking_ext": {"denier": 20.0, "stretch_power": 1.3, "fresnel_beta": 1.0, "absorption_k": 0.05},
}
MANIFEST = {"normal_convention": "direct_x", "optics": {"version": 1},
            "glb_sheen_mapping": {"mode": "weighted_fuzz_color"}}
PNG = b"\x89PNG\r\n\x1a\n"


def fixture():
    bindings = {}
    for i, name in enumerate(("base_color", "normal", "orm", "micro_normal", "optics")):
        bindings[name] = {"texture": i, "tex_coord": 0,
                          "transfer": "srgb_rgb_linear_alpha" if i == 0 else "linear"}
    extras = {
        "schema_version": 1, "role": "stocking",
        "openpbr_surface": copy.deepcopy(SURFACE),
        "stocking_optics": {"mode": "v1"},
        "texture_bindings": bindings,
        "normals": {"macro_y": "positive", "micro_y": "negative", "micro_uv_scale": [6, 6]},
        "direction_basis": {"basis": "explicit_mikktspace_core_uv"},
    }
    ext = {
        "KHR_materials_sheen": {"sheenColorFactor": [0.14, 0.16, 0.18], "sheenRoughnessFactor": 0.58},
        "KHR_materials_clearcoat": {"clearcoatFactor": 0.15, "clearcoatRoughnessFactor": 0.27},
        "KHR_materials_anisotropy": {"anisotropyStrength": 0.61, "anisotropyRotation": 1.57079632679},
        "KHR_materials_specular": {"specularFactor": 0.4},
    }
    bin_data = PNG * 5
    doc = {
        "asset": {"version": "2.0"},
        "materials": [{
            "alphaMode": "BLEND", "doubleSided": True,
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0},
                                     "metallicRoughnessTexture": {"index": 2},
                                     "roughnessFactor": 1.0, "metallicFactor": 0.0},
            "occlusionTexture": {"index": 2}, "normalTexture": {"index": 1},
            "extensions": ext, "extras": {"reachin_stockings": extras},
        }],
        "meshes": [{"primitives": [{"material": 0}]}],
        "extensionsUsed": sorted(ext),
        "textures": [{"source": i} for i in range(5)],
        "images": [{"mimeType": "image/png", "bufferView": i} for i in range(5)],
        "bufferViews": [{"buffer": 0, "byteOffset": len(PNG) * i, "byteLength": len(PNG)}
                        for i in range(5)],
    }
    return doc, bin_data


def pack(doc, binary):
    raw = json.dumps(doc).encode()
    raw += b" " * (-len(raw) % 4)
    return struct.pack("<4sIII4s", b"glTF", 2, 28 + len(raw) + len(binary), len(raw), b"JSON") + raw + \
        struct.pack("<I4s", len(binary), b"BIN\0") + binary


def mtlx_fixture(package):
    root = ET.Element("materialx", {"version": "1.39", "colorspace": "lin_rec709"})
    shader = ET.SubElement(root, "open_pbr_surface", {"name": "SR_Stocking_OpenPBR"})
    graph = ET.SubElement(root, "nodegraph", {"name": "NG_ReachinStocking"})
    for name in ("base_weight", "base_diffuse_roughness", "specular_weight",
                 "specular_roughness_anisotropy", "specular_ior", "coat_weight",
                 "coat_roughness", "coat_darkening", "fuzz_weight", "fuzz_roughness"):
        ET.SubElement(shader, "input", {"name": name, "type": "float", "value": str(SURFACE[name])})
    for name, output in (("base_color", "out_color"), ("specular_roughness", "out_roughness"),
                         ("geometry_opacity", "out_opacity"), ("geometry_normal", "out_normal")):
        kind = {"base_color": "color3", "specular_roughness": "float",
                "geometry_opacity": "float", "geometry_normal": "vector3"}[name]
        ET.SubElement(shader, "input", {"name": name, "type": kind,
                                       "nodegraph": "NG_ReachinStocking", "output": output})
        out = ET.SubElement(graph, "output", {"name": output})
        if output == "out_opacity":
            out.set("nodename", "sep_dsa")
            out.set("output", "outa")
    ET.SubElement(shader, "input", {"name": "fuzz_color", "type": "color3", "value": "0.7,0.8,0.9"})
    ET.SubElement(shader, "input", {"name": "geometry_thin_walled", "type": "boolean", "value": "true"})
    ET.SubElement(graph, "output", {"name": "out_ao"})
    ET.SubElement(graph, "output", {"name": "out_metalness"})
    disp = ET.SubElement(root, "displacement", {"name": "DISP_Stocking_SubD"})
    ET.SubElement(disp, "input", {"name": "displacement", "nodegraph": "NG_ReachinStocking", "output": "out_displacement"})
    mat = ET.SubElement(root, "surfacematerial", {"name": "MI_Stocking_OpenPBR"})
    ET.SubElement(mat, "input", {"name": "surfaceshader", "nodename": "SR_Stocking_OpenPBR"})
    ET.SubElement(mat, "input", {"name": "displacementshader", "nodename": "DISP_Stocking_SubD"})
    nm = ET.SubElement(graph, "normalmap", {"name": "nm_stocking"})
    ET.SubElement(nm, "input", {"name": "in", "nodename": "img_normal"})
    (package / "textures").mkdir()
    for name, file, space in (
        ("img_base_color", "BaseColor.png", "srgb_texture"),
        ("img_dsa", "DenierStretchAlpha.png", "Raw"),
        ("img_normal", "Normal.png", "Raw"),
        ("img_orm", "ORM.png", "Raw"),
        ("img_displacement16", "Displacement16.png", "Raw"),
    ):
        img = ET.SubElement(graph, "image", {"name": name})
        ET.SubElement(img, "input", {"name": "file", "value": f"textures/{file}", "colorspace": space})
        (package / "textures" / file).write_bytes(PNG)
    return root


class InventoryTests(unittest.TestCase):
    def test_same_surface_f32_and_types(self):
        as_f32 = struct.unpack("<f", struct.pack("<f", 0.31))[0]
        self.assertTrue(same_surface({"r": 0.31}, {"r": as_f32}))
        self.assertFalse(same_surface({"r": True}, {"r": 1}))
        self.assertFalse(same_surface({"r": 0.31}, {"r": 0.32}))

    def test_glb_rejects_bad_chunks(self):
        doc, binary = fixture()
        valid = pack(doc, binary)
        self.assertEqual(unpack_glb(valid), (doc, binary))
        with self.assertRaises(ValueError):
            unpack_glb(valid[:-1])
        bad = bytearray(valid)
        bad[16:20] = b"BAD!"
        with self.assertRaises(ValueError):
            unpack_glb(bad)

    def test_glb_material_scope_and_invalid_payload(self):
        doc, binary = fixture()
        result = glb_inventory(doc, binary, SURFACE, MANIFEST)
        self.assertEqual(result["private_v1"]["optics_mode"], "v1")
        self.assertFalse(result["private_v1"]["blender_native_consumer"])
        wrong = copy.deepcopy(doc)
        wrong["materials"][0]["extras"]["reachin_stockings"]["openpbr_surface"]["coat_weight"] = 0.1
        with self.assertRaisesRegex(ValueError, "external material JSON"):
            glb_inventory(wrong, binary, SURFACE, MANIFEST)
        wrong = copy.deepcopy(doc)
        wrong["materials"][0]["extras"]["reachin_stockings"]["texture_bindings"]["optics"]["transfer"] = "sRGB"
        with self.assertRaisesRegex(ValueError, "transfer mismatch"):
            glb_inventory(wrong, binary, SURFACE, MANIFEST)
        wrong = copy.deepcopy(doc)
        wrong["materials"][0]["extensions"]["KHR_materials_specular"]["specularFactor"] = 0.0
        with self.assertRaisesRegex(ValueError, "specular weight"):
            glb_inventory(wrong, binary, SURFACE, MANIFEST)
        with self.assertRaisesRegex(ValueError, "manifest and V1 optics"):
            glb_inventory(doc, binary, SURFACE, {"normal_convention": "direct_x"})

    def test_materialx_sources_and_omissions(self):
        with tempfile.TemporaryDirectory() as name:
            package = Path(name)
            graph = mtlx_fixture(package)
            out = materialx_inventory(graph, SURFACE, MANIFEST, package)
            self.assertIn("geometry_thin_walled", out["present_stocking_inputs"])
            self.assertIn("Optics_V1", out["not_encoded"])
            self.assertIn("negative_Y", out["normal_convention_risk"])
            (package / "textures/Normal.png").unlink()
            with self.assertRaisesRegex(ValueError, "image file"):
                materialx_inventory(graph, SURFACE, MANIFEST, package)

    def test_materialx_rejects_wrong_opacity_or_scalar(self):
        with tempfile.TemporaryDirectory() as name:
            package = Path(name)
            graph = mtlx_fixture(package)
            wrong = copy.deepcopy(graph)
            wrong.find("nodegraph/output[@name='out_opacity']").set("output", "outb")
            with self.assertRaisesRegex(ValueError, "DSA alpha"):
                materialx_inventory(wrong, SURFACE, MANIFEST, package)
            wrong = copy.deepcopy(graph)
            wrong.find("open_pbr_surface/input[@name='specular_weight']").set("value", "0.8")
            with self.assertRaisesRegex(ValueError, "scalar mismatch"):
                materialx_inventory(wrong, SURFACE, MANIFEST, package)

    def test_package_inventory_does_not_claim_usd(self):
        with tempfile.TemporaryDirectory() as name:
            package = Path(name)
            doc, binary = fixture()
            (package / "stocking_lod0.glb").write_bytes(pack(doc, binary))
            (package / "openpbr_material.json").write_text(json.dumps(SURFACE))
            (package / "manifest.json").write_text(json.dumps(MANIFEST))
            (package / "import_blender.py").write_text("# test-only script\n")
            ET.ElementTree(mtlx_fixture(package)).write(package / "stocking.mtlx")
            out = audit(package)
            self.assertEqual(out["usd"]["delivered_files"], [])
            self.assertIn("not_emitted", out["usd"]["support"])
            (package / "claimed.usda").write_text("#usda 1.0")
            with self.assertRaisesRegex(ValueError, "USD delivery"):
                audit(package)


if __name__ == "__main__":
    unittest.main()
