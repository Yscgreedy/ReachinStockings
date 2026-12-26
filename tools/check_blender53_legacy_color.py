"""Actual Blender 5.3 generated legacy importer, no native ABI required.

Without an argument: execute the template on a synthetic textured package.
With PACKAGE: execute the real CLI-emitted script and check its baked textures.
This is a color-boundary/graph test, not rendered BRDF parity.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_blender53_managed_axis import (
    BASE_SURFACE, DIRECTION, MANIFEST, template_text, write_gltf_axis_fixture,
)

SPACES = (
    ("Linear Rec.709", "lin_rec709_scene", ((1., 0., 0.), (0., 1., 0.), (0., 0., 1.))),
    ("ACEScg", "lin_ap1_scene", (
        (0.6130974, 0.3395231, 0.0473795),
        (0.0701937, 0.9163539, 0.0134524),
        (0.0206156, 0.1095698, 0.8698146),
    )),
    ("Linear Rec.2020", "lin_rec2020_scene", (
        (0.6274039, 0.3292830, 0.0433131),
        (0.0690973, 0.9195404, 0.0113623),
        (0.0163914, 0.0880133, 0.8955953),
    )),
)
FUZ = [0.8, 0.1, 0.2]


def png(width, height, depth, kind, pixel_row):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    data = b"".join(b"\0" + pixel_row for _ in range(height))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, depth, kind, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(data)) + chunk(b"IEND", b"")


def make_package(directory, case="valid"):
    directory.mkdir()
    path = directory / "stocking_lod0.glb"
    write_gltf_axis_fixture(path)
    raw = path.read_bytes()
    size, = struct.unpack_from("<I", raw, 12)
    doc = json.loads(raw[20:20+size])
    binary = bytearray(raw[28+size:])
    mat, = doc["materials"]
    doc["asset"]["generator"] = ("Generic glTF writer" if case == "generic"
                                  else "ReachinStockings 0.1.0")
    mat["name"] = "MI_Stocking_Procedural"
    mat["pbrMetallicRoughness"] = {
        "baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 2},
        "metallicFactor": 0.0, "roughnessFactor": 1.0,
    }
    mat["normalTexture"] = {"index": 1, "scale": 1.0}
    mat["occlusionTexture"] = {"index": 2, "strength": 1.0}
    mat["extensions"].update({
        "KHR_materials_sheen": {"sheenColorFactor": [c*.25 for c in FUZ], "sheenRoughnessFactor": .55},
        "KHR_materials_clearcoat": {"clearcoatFactor": .1, "clearcoatRoughnessFactor": .4},
        "KHR_materials_specular": {"specularFactor": .7},
    })
    doc["extensionsUsed"] = list(mat["extensions"])
    # All negative layouts still load through Blender's standard importer.
    # Reusing an existing PNG is important: accepting only distinct SHA sets
    # would not catch these additional semantic bindings.
    if case == "sheen_uses_orm":
        mat["extensions"]["KHR_materials_sheen"]["sheenColorTexture"] = {"index": 2}
    elif case == "specular_uses_orm":
        mat["extensions"]["KHR_materials_specular"]["specularColorTexture"] = {"index": 2}
    elif case == "coat_uses_base":
        mat["extensions"]["KHR_materials_clearcoat"]["clearcoatTexture"] = {"index": 0}
    elif case == "emissive_uses_orm":
        mat["emissiveFactor"] = [0.2, 0.1, 0.3]
        mat["emissiveTexture"] = {"index": 2}
    elif case == "other_texcoord":
        mat["normalTexture"]["texCoord"] = 1
        attrs = doc["meshes"][0]["primitives"][0]["attributes"]
        attrs["TEXCOORD_1"] = attrs["TEXCOORD_0"]
    elif case == "texture_transform":
        mat["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] = {
            "KHR_texture_transform": {"offset": [0.1, 0.2]}}
        doc["extensionsUsed"].append("KHR_texture_transform")
    elif case == "scalar_transmission":
        mat["extensions"]["KHR_materials_transmission"] = {"transmissionFactor": 0.42}
        doc["extensionsUsed"].append("KHR_materials_transmission")
    surface = {**BASE_SURFACE, "fuzz_color": FUZ, "fuzz_weight": .25, "fuzz_roughness": .55,
               "coat_weight": .1, "coat_roughness": .4, "specular_weight": .7,
               "geometry_thin_walled": True}
    if case != "old_package":
        # serde_json's Value may stringify the same core f32 as an extended
        # f64 decimal. This must still recognize the exact authored core color.
        embedded_surface = {**surface, "fuzz_color": list(struct.unpack("<3f", struct.pack("<3f", *FUZ)))}
        if case == "conflicting_fuzz":
            embedded_surface["fuzz_color"] = [.2, .1, .8]
        mat["extras"] = {"reachin_stockings": {
            "schema_version": 2 if case == "unknown_schema" else 1,
            "role": "stocking", "direction_basis": DIRECTION, "openpbr_surface": embedded_surface,
            "texture_bindings": {
                "base_color": {"texture": 0, "tex_coord": 0,
                               "transfer": "linear" if case == "conflicting_transfer" else "srgb_rgb_linear_alpha"},
                "normal": {"texture": True if case == "boolean_binding" else 1, "tex_coord": 0, "transfer": "linear"},
                "orm": {"texture": 2, "tex_coord": 0, "transfer": "linear"},
                "micro_normal": {"texture": 3, "tex_coord": 0, "transfer": "linear"},
                "optics": {"texture": 4, "tex_coord": 0, "transfer": "linear"},
            },
        }}
    # Nonneutral RGB and alpha; distinguish all encoded data channels.
    textures = {
        "BaseColor": png(256, 256, 8, 6, bytes((121, 52, 209, 95, 212, 79, 27, 178))*128),
        "Normal": png(256, 256, 8, 6, bytes((114, 142, 254, 255, 142, 114, 254, 255))*128),
        "ORM": png(256, 256, 8, 6, bytes((203, 61, 0, 255, 195, 67, 0, 255))*128),
    }
    # Current packages also embed V1 delivery-only micro/optics textures.
    # These are not standard glTF material inputs, and may carry samplers.
    if case != "old_package":
        textures["MicroDetail_Normal"] = png(16, 16, 8, 6, bytes((118, 139, 254, 255))*16)
        textures["OpticsV1"] = png(256, 256, 8, 6, bytes((140, 68, 21, 255))*256)
        doc["samplers"] = [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497},
                           {"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 33071}]
    doc["images"], doc["textures"] = [], []
    for index, (name, data) in enumerate(textures.items()):
        binary += bytes(-len(binary) % 4)
        view_id = len(doc["bufferViews"])
        doc["bufferViews"].append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(data)})
        binary += data
        doc["images"].append({"name": name, "mimeType": "image/png", "bufferView": view_id})
        doc["textures"].append({"source": index, **({"sampler": index-3} if index >= 3 else {})})
    binary += bytes(-len(binary) % 4)
    doc["buffers"][0]["byteLength"] = len(binary)
    encoded = json.dumps(doc, separators=(",", ":")).encode()
    encoded += b" " * (-len(encoded) % 4)
    path.write_bytes(struct.pack("<4sIII4s", b"glTF", 2, 28+len(encoded)+len(binary), len(encoded), b"JSON")
                     + encoded + struct.pack("<I4s", len(binary), b"BIN\0") + binary)
    (directory / "openpbr_material.json").write_text(json.dumps(surface), encoding="utf-8")
    metadata = {**MANIFEST, "optics": {
        "version": 1, "encoding": "linear_rgb8", "file": "textures/OpticsV1.png",
        "channels": {"r": "dynamic_projected_coverage",
                     "g": "covered_transmission_at_normal_incidence", "b": "static_opacity"},
        "stretch": "baked_rest_fit", "fresnel_beta": 1.0, "min_abs_ndotv": .09,
    }}
    (directory / "manifest.json").write_text(json.dumps(metadata), encoding="utf-8")
    (directory / "import_blender.py").write_text(template_text(), encoding="utf-8")
    td = directory / "textures"
    td.mkdir()
    (td / "OpticsV1.png").write_bytes(png(256, 256, 8, 2, bytes((140, 68, 21, 150, 72, 18))*128))
    (td / "MicroDetail_Normal.png").write_bytes(png(16, 16, 8, 6, bytes((118, 139, 254, 255))*16))
    (td / "Displacement16.png").write_bytes(png(16, 16, 16, 0, struct.pack(">H", 31725)*16))


def setting_state():
    s = bpy.data.colorspace
    sc = bpy.context.scene
    return (s.working_space, s.working_space_interop_id, s.ocio_config_source,
            s.is_missing_opencolorio_config, s.is_failed_opencolorio_config,
            sc.display_settings.display_device, sc.view_settings.view_transform,
            sc.view_settings.look, sc.view_settings.exposure, sc.view_settings.gamma)


def run_import(package):
    return runpy.run_path(str(package / "import_blender.py"), run_name="__main__")


def validate_color(package, matrix, expected_space, synthetic=False):
    old_settings = setting_state()
    # A user image referencing the exact external file must not be recolored.
    micro_path = package / "textures" / "MicroDetail_Normal.png"
    keep = bpy.data.images.load(str(micro_path), check_existing=False)
    keep_before = (keep.as_pointer(), keep.colorspace_settings.name, keep.colorspace_settings.interop_id)
    result = run_import(package)
    plan = result["color_plan"]
    assert plan is not None, "The exact generated package must enter the guarded color path"
    bsdf = result["bsdf"]
    canonical = result["openpbr"]["fuzz_color"]
    actual = tuple(bsdf.inputs["Sheen Tint"].default_value)
    expected = tuple(sum(a*b for a, b in zip(row, canonical)) for row in matrix) + (1.,)
    error = max(abs(a-b) for a,b in zip(actual, expected))
    assert error < 3e-6 and not bsdf.inputs["Sheen Tint"].is_linked, (actual, expected)
    assert tuple(bsdf.inputs["Specular Tint"].default_value) == (1., 1., 1., 1.)
    assert abs(bsdf.inputs["Specular IOR Level"].default_value - .5 * result["openpbr"]["specular_weight"]) < 1e-6
    assert bsdf.inputs["Base Color"].is_linked and bsdf.inputs["Alpha"].is_linked
    assert bsdf.inputs["Roughness"].is_linked and bsdf.inputs["Normal"].is_linked
    assert result["mat"].node_tree
    assert bsdf.inputs["Thin Wall"].default_value == result["openpbr"]["geometry_thin_walled"]
    assert bsdf.inputs["Transmission Weight"].default_value == 0.0
    assert setting_state() == old_settings and setting_state()[1] == expected_space
    assert keep_before == (keep.as_pointer(), keep.colorspace_settings.name, keep.colorspace_settings.interop_id)
    expected_hashes = plan[1]
    roles = {}
    external = {
        hashlib.sha256((package / "textures" / n).read_bytes()).hexdigest(): n
        for n in ("OpticsV1.png", "MicroDetail_Normal.png", "Displacement16.png")
        if (package / "textures" / n).is_file()
    }
    for image in bpy.data.images:
        if image == keep:
            continue
        if image.packed_file:
            digest = hashlib.sha256(image.packed_file.data).hexdigest()
            if digest not in expected_hashes:
                continue
            role = expected_hashes[digest]
        elif image.filepath and Path(bpy.path.abspath(image.filepath)).is_file():
            digest = hashlib.sha256(Path(bpy.path.abspath(image.filepath)).read_bytes()).hexdigest()
            if digest not in external:
                continue
            role = "data"
        else:
            continue
        c = image.colorspace_settings
        assert c.interop_id in (("data",) if role == "data" else ("srgb_rec709_scene", "srgb_rec709_display"))
        assert c.is_data == (role == "data")
        pixel_sha = hashlib.sha256(struct.pack(f"<{len(image.pixels)}f", *image.pixels[:])).hexdigest()
        roles[digest] = (role, pixel_sha)
    assert set(roles) == set(expected_hashes) | set(external), (roles, expected_hashes, external)
    if synthetic:
        assert len(roles) == 6
    return {"rgb": actual, "error": error, "images": roles}


def test_spaces(package, synthetic=False):
    rows = []
    baseline = None
    for name, interop, matrix in SPACES:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        if bpy.data.colorspace.working_space != name:
            assert bpy.ops.wm.set_working_color_space(working_space=name, convert_colors=True) == {"FINISHED"}
        row = validate_color(package, matrix, interop, synthetic)
        if baseline is None:
            baseline = row["images"]
        assert row["images"] == baseline, (name, row["images"], baseline)
        rows.append({"space": interop, **row})
    return rows


def custom_child(package, case):
    if case == "renamed":
        assert bpy.data.colorspace.working_space_interop_id == "lin_ap1_scene"
        row = validate_color(package, SPACES[1][2], "lin_ap1_scene", True)
        assert any(img.colorspace_settings.name == "Reachin Test Data" for img in bpy.data.images)
        print("LEGACY_OCIO_CUSTOM_RENAMED_PASS", json.dumps(row))
        return
    required_space = "lin_p3d65_scene" if case == "unsupported" else "lin_ap1_scene"
    assert bpy.data.colorspace.working_space_interop_id == required_space
    mesh = bpy.data.meshes.new("Existing user's mesh")
    obj = bpy.data.objects.new("Existing user's object", mesh)
    bpy.context.scene.collection.objects.link(obj)
    mat = bpy.data.materials.new("Existing user's material")
    mesh.materials.append(mat)
    image = bpy.data.images.new("Existing user's image", 1, 1)
    def data_state():
        return (setting_state(), tuple(tuple(sorted(x.as_pointer() for x in collection))
                    for collection in (bpy.data.objects, bpy.data.meshes, bpy.data.materials,
                                       bpy.data.images, bpy.data.node_groups, bpy.data.collections)),
                obj.active_material.as_pointer(), image.colorspace_settings.name)
    before = data_state()
    try:
        run_import(package)
        raise AssertionError("Unsupported working space accepted for a valid generated package")
    except ValueError as exc:
        expected_error = ("unsupported working color space" if case == "unsupported"
                          else "OCIO lacks a valid srgb texture interop ID")
        assert expected_error in str(exc), exc
    assert data_state() == before
    print("LEGACY_OCIO_" + case.upper() + "_NO_MUTATION_PASS")


def custom_process(temporary, package, case):
    source = Path(bpy.utils.system_resource("DATAFILES", path="colormanagement"))
    root = temporary / f"ocio-{case}"
    shutil.copytree(source, root)
    config = root / "config.ocio"
    text = config.read_text(encoding="utf-8")
    role = "  scene_linear: Linear Rec.709"
    assert text.count(role) == 1
    if case == "renamed":
        text = text.replace(role, "  scene_linear: ACEScg").replace("Non-Color", "Reachin Test Data")
    elif case == "missing_interop":
        text = text.replace(role, "  scene_linear: ACEScg")
        # Retain a working byte-image role but remove the required explicit
        # Rec.709 sRGB interchange identities from this test configuration.
        text = text.replace("interop_id: srgb_rec709_display", "interop_id: custom_srgb")
        text = text.replace("srgb_rec709_display, srgb_rec709_scene, ", "")
    else:
        text = text.replace(role, "  scene_linear: Linear DCI-P3 D65")
    config.write_text(text, encoding="utf-8")
    home = temporary / f"home-{case}"
    home.mkdir()
    env = {**os.environ, "OCIO": str(config), "BLENDER_USER_RESOURCES": str(home)}
    child = subprocess.run(
        [bpy.app.binary_path, "--background", "--factory-startup", "--threads", "1",
         "--python-exit-code", "1", "--python", str(Path(__file__).resolve()),
         "--", "--custom", case, str(package)],
        env=env, capture_output=True, text=True, timeout=45,
    )
    print(child.stdout, child.stderr)
    marker = ("LEGACY_OCIO_CUSTOM_RENAMED_PASS" if case == "renamed"
              else "LEGACY_OCIO_" + case.upper() + "_NO_MUTATION_PASS")
    assert child.returncode == 0 and child.stdout.count(marker) == 1, child.returncode
    if case == "renamed":
        return json.loads(next(line[len(marker)+1:] for line in child.stdout.splitlines()
                               if line.startswith(marker + " ")))



def main():
    args = sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else []
    if args[:1] == ["--custom"]:
        custom_child(Path(args[2]), args[1])
        return
    with tempfile.TemporaryDirectory() as td:
        temporary = Path(td)
        package = temporary / "package-valid"
        make_package(package)
        rows = test_spaces(package, True)
        for case in ("old_package", "scalar_transmission", "generic", "unknown_schema", "conflicting_fuzz", "conflicting_transfer",
                     "boolean_binding", "sheen_uses_orm", "specular_uses_orm", "coat_uses_base", "emissive_uses_orm",
                     "other_texcoord", "texture_transform"):
            variant = temporary / case
            make_package(variant, case)
            bpy.ops.wm.read_factory_settings(use_empty=True)
            assert bpy.ops.wm.set_working_color_space(working_space="ACEScg", convert_colors=True) == {"FINISHED"}
            if case in ("old_package", "scalar_transmission"):
                validate_color(variant, SPACES[1][2], "lin_ap1_scene", True)
            else:
                result = run_import(variant)
                assert result["color_plan"] is None
                # Old importer wrote raw numeric fuzz to this socket; D must
                # not reinterpret arbitrary/unknown/conflicting sidecars.
                assert max(abs(x-y) for x,y in zip(result["bsdf"].inputs["Sheen Tint"].default_value, (*FUZ, 1.))) < 1e-6
        custom = custom_process(temporary, package, "renamed")
        assert custom["images"] == json.loads(json.dumps(rows[0]["images"]))
        custom_process(temporary, package, "unsupported")
        custom_process(temporary, package, "missing_interop")
        print("BLENDER53_LEGACY_COLOR_SYNTHETIC_PASS", json.dumps(rows))
    if args:
        package = Path(args[0]).resolve()
        assert (package / "import_blender.py").read_text(encoding="utf-8") == template_text()
        print("BLENDER53_LEGACY_COLOR_PACKAGE_PASS", json.dumps(test_spaces(package)))


if __name__ == "__main__":
    main()
