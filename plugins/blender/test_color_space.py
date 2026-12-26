"""Installed Blender 5.3 OCIO boundary regression, without changing any user file.

The default mode builds a Python-only ZIP for synthetic adapter/recipe tests.
CI supplies --lib to additionally exercise the genuine native generation operator.
"""
from __future__ import annotations

import argparse
from array import array
import hashlib
import json
import math
import os
import runpy
import shutil
import subprocess
import struct
import sys
import tempfile
from pathlib import Path

import bpy

# Independent Rec.709-to-AP1 (Bradford-adapted ACEScg) and Rec.2020 primary
# transforms, not calls to the same mathutils method as the implementation.
# Matrix precision differs slightly from Blender's float implementation.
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
CORE_RGB = {
    "base_color": (0.8, 0.10, 0.20),
    "coat_color": (0.10, 0.2, 0.8),
    "fuzz_color": (0.3, 0.3, 0.3),
    "specular_color": (0.65, 0.15, 0.35),
}
SOCKETS = {"base_color": "Base Color", "coat_color": "Coat Tint", "fuzz_color": "Sheen Tint",
           "specular_color": "Specular Tint"}
PROBE_COLORS = (*CORE_RGB.values(), (1., 1., 1.), (0., 0., 0.))


def near(actual, expected, tolerance, label):
    assert len(actual) == len(expected)
    err = max(abs(float(a) - float(b)) for a, b in zip(actual, expected))
    assert all(math.isfinite(float(x)) for x in actual) and err <= tolerance, (
        label, tuple(actual), tuple(expected), err, tolerance,
    )
    return err


def f32(value):
    return struct.unpack("f", struct.pack("f", value))[0]


def matrix_rgb(matrix, rgb):
    return tuple(sum(a * b for a, b in zip(row, rgb)) for row in matrix)


def rgba_texture(pixel, n=2, color_space=0):
    # Different rows/pixels catch accidental channel/pixel/alpha changes.
    count = n * n
    channels = len(pixel)
    raw = bytes((component + (i % 3) * (j + 1)) % 256
                for i in range(count) for j, component in enumerate(pixel))
    return dict(width=n, height=n, channels=channels, bytes=raw, color_space=color_space)


def switch_space(name, interop_id):
    # ONLY the isolated test intentionally changes the native file setting.
    if bpy.data.colorspace.working_space != name:
        assert bpy.ops.wm.set_working_color_space(working_space=name, convert_colors=True) == {"FINISHED"}
    assert bpy.data.colorspace.working_space == name
    assert bpy.data.colorspace.working_space_interop_id == interop_id


def image_receipt(image):
    assert image.packed_file is not None and image.alpha_mode == "CHANNEL_PACKED"
    return (
        image.colorspace_settings.name, image.colorspace_settings.interop_id,
        image.colorspace_settings.is_data, hashlib.sha256(image.packed_file.data).hexdigest(),
        hashlib.sha256(struct.pack(f"<{len(image.pixels)}f", *image.pixels[:])).hexdigest(),
    )


def normalized_snapshot(material):
    # Compare packed payload bytes and actual float pixel arrays, as well as
    # metadata. Use semantic node labels, not mutable datablock display names.
    result = {}
    for node in material.node_tree.nodes:
        if node.type == "TEX_IMAGE" and node.image is not None:
            result[node.label] = image_receipt(node.image)
        if node.type == "GROUP" and node.node_tree is not None:
            for child in node.node_tree.nodes:
                if child.type == "TEX_IMAGE" and child.image is not None:
                    result[node.label + "::" + child.label] = image_receipt(child.image)
    assert len(result) >= 5, result
    return result


def legacy_image_receipt(tex, colorspace):
    """Old, literal default-color-space adapter path as an independent byte control."""
    width, height = tex["width"], tex["height"]
    is_u16 = "values" in tex
    values = array("f")
    if is_u16:
        for y in range(height - 1, -1, -1):
            for item in tex["values"][y * width:(y + 1) * width]:
                v = item / 65535.0
                values.extend((v, v, v, 1.0))
    else:
        channels = tex["channels"]
        raw = tex["bytes"]
        for y in range(height - 1, -1, -1):
            for x in range(width):
                start = (y * width + x) * channels
                pixel = [v / 255.0 for v in raw[start:start + channels]]
                if channels == 3:
                    pixel.append(1.0)
                values.extend(pixel)
    image = bpy.data.images.new("Legacy-reference", width=width, height=height,
                                alpha=True, float_buffer=is_u16)
    try:
        image.colorspace_settings.name = colorspace
        image.alpha_mode = "CHANNEL_PACKED"
        image.pixels.foreach_set(values)
        image.pack()
        return image_receipt(image)
    finally:
        bpy.data.images.remove(image)


def synthetic_graph(materials, name):
    mesh = bpy.data.meshes.new(name + "_mesh")
    mesh.from_pydata([(0., 0., 0.), (1., 0., 0.), (0., 1., 0.)], [], [(0, 1, 2)])
    uv = mesh.uv_layers.new(name="UVMap")
    for loop, coord in zip(uv.data, ((0., 0.), (1., 0.), (0., 1.))):
        loop.uv = coord
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    values = {k: list(v) for k, v in CORE_RGB.items()}
    values.update({
        "geometry_opacity": 0.61, "geometry_thin_walled": True,
        "specular_roughness": 0.37, "specular_roughness_anisotropy": 0.45,
        "coat_weight": 0.18, "fuzz_weight": 0.24, "stocking_ext": {"fresnel_beta": 1.05},
    })
    textures = {
        "base_color": rgba_texture((16, 201, 45, 123), color_space=1),
        "orm": rgba_texture((39, 203, 129, 255)),
        "normal": rgba_texture((126, 130, 251, 255)),
        "micro_detail_normal": rgba_texture((130, 126, 252, 255), n=64),
        "micro_knit_axis": rgba_texture((149, 165, 215, 230), n=64),
        "optics_v1": rgba_texture((63, 24, 28), n=256),
        "displacement_u16": {"width": 2, "height": 2, "values": [123, 20000, 44000, 65535]},
    }
    info = dict(result_flags=1, texture_resolution=256, optics_v1_width=256, optics_v1_height=256)
    _, cap = materials.on_stocking_generated(obj, values, info, textures)
    mat = obj.active_material
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    assert cap["optics_mode"] == "optics_v1" and cap["tangent_mode"] == "micro_knit_axis"
    assert bsdf.inputs["Base Color"].is_linked and bsdf.inputs["Alpha"].is_linked
    assert bsdf.inputs["Transmission Weight"].default_value == 0.0
    assert bsdf.inputs["Thin Wall"].default_value
    assert bsdf.inputs["Roughness"].is_linked and bsdf.inputs["Metallic"].is_linked
    assert bsdf.inputs["Normal"].is_linked and bsdf.inputs["Tangent"].is_linked
    snapshot = normalized_snapshot(mat)
    assert len(snapshot) == 7, snapshot.keys()
    labels_to_source = {
        "BaseColor (sRGB, linear A)": "base_color",
        "ORM (Non-Color)": "orm",
        "Normal (Non-Color)": "normal",
        "MicroDetail_Normal (Non-Color)": "micro_detail_normal",
        "Knit axis (Non-Color)": "micro_knit_axis",
        "Displacement16 (Non-Color)": "displacement_u16",
    }
    for label, entry in snapshot.items():
        if label.startswith("BaseColor"):
            assert entry[:3] == ("sRGB", "srgb_rec709_display", False), (label, entry)
        else:
            assert entry[:3] == ("Non-Color", "data", True), (label, entry)
        source = labels_to_source.get(label, "optics_v1" if label.startswith("Reachin Optics V1") else None)
        assert source and source in textures, label
        if cap["color_management"]["build_working_space"] == "lin_rec709_scene":
            assert entry == legacy_image_receipt(
                textures[source], "sRGB" if source == "base_color" else "Non-Color"
            ), (label, entry)
    for label, expected in (("Mikk U basis", (1., .5, .5, 1.)),
                            ("Mikk V basis", (.5, 1., .5, 1.))):
        node = next(n for n in mat.node_tree.nodes if n.label == label)
        assert tuple(node.inputs["Color"].default_value) == expected
    return obj, bsdf, snapshot, cap


def remove_synthetic(materials, obj):
    mesh, material = obj.data, obj.active_material
    bpy.data.objects.remove(obj, do_unlink=True)
    bpy.data.meshes.remove(mesh)
    materials.discard_unused_material(material)


def state(settings):
    return tuple(settings.base_color), settings.recipe_json, settings.use_exact_recipe_json


def reject_picker(settings, value):
    before = state(settings)
    settings.base_color_picker = value
    assert state(settings) == before, (value, before, state(settings))
    assert settings.base_color_error, value


def load_recipe(path, settings):
    assert bpy.ops.reachin.load_recipe_json(filepath=str(path)) == {"FINISHED"}
    assert settings.use_exact_recipe_json and settings.recipe_json == path.read_text(encoding="utf-8")


def invalid_recipe(settings, path, candidate):
    before = state(settings)
    path.write_text(json.dumps(candidate), encoding="utf-8")
    try:
        status = bpy.ops.reachin.load_recipe_json(filepath=str(path))
        assert status == {"CANCELLED"}, status
    except RuntimeError:  # bpy raises on an operator ERROR report
        pass
    assert state(settings) == before


def native_generate(abi, color_space, settings, library, matrix):
    expected_design = json.loads(settings.recipe_json)
    expected_color = expected_design["textile"]["base_color"]
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.micro_knit_axis = True
    settings.rebuild_material = True
    assert bpy.ops.reachin.generate_stocking() == {"FINISHED"}
    obj = settings.generated_bundled_object
    assert obj and len(obj.data.polygons) > 0 and obj.active_material
    persisted = json.loads(obj.reachin_stockings.recipe_json)
    # Both exact-load and UI-edited paths keep core values, independent of scene color space.
    assert persisted["textile"]["base_color"] == expected_color
    with abi.generate_static_assets(library, obj.reachin_stockings.recipe_json) as handle:
        mat = handle.material()
        bsdf = next(n for n in obj.active_material.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        for field, socket in SOCKETS.items():
            expected = matrix_rgb(matrix, mat[field])
            near(bsdf.inputs[socket].default_value, (*expected, 1.), 3e-6, field)
            near(color_space.scene_linear_to_core_rgb(bsdf.inputs[socket].default_value[:3]),
                 mat[field], 3e-6, field + " reverse")
        assert len(obj.data.polygons) == handle.lod0_mesh()["triangle_count"]
    assert library.reachin_live_handle_count() == 0
    return len(obj.data.polygons), normalized_snapshot(obj.active_material)


def install_zip(archive):
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}


def unsupported_probe(archive):
    """Run in a fresh Blender process with only an isolated OCIO role changed."""
    install_zip(archive)
    from reachin_stockings import color_space, materials
    switch_space("Linear DCI-P3 D65", "lin_p3d65_scene")
    settings = bpy.context.scene.reachin_stockings
    old = state(settings)
    reject_picker(settings, (0.25, 0.25, 0.25))
    assert "unsupported working color space" in settings.base_color_error
    try:
        color_space.core_rgb_to_scene_linear((.3, .4, .5))
        raise AssertionError("Unsupported working space accepted")
    except ValueError as exc:
        assert "unsupported working color space" in str(exc)
    mesh = bpy.data.meshes.new("Existing_mesh")
    obj = bpy.data.objects.new("Existing", mesh)
    old_mat = bpy.data.materials.new("Existing_user_material")
    mesh.materials.append(old_mat)
    ids_before = {m.as_pointer() for m in bpy.data.materials}
    for field in ("base_color", "specular_color"):
        try:
            materials.on_stocking_generated(obj, {field: [0.3, 0.4, 0.5]}, {})
            raise AssertionError("Unsupported material generation accepted")
        except ValueError as exc:
            assert "unsupported working color space" in str(exc)
        assert obj.active_material == old_mat and {m.as_pointer() for m in bpy.data.materials} == ids_before
    assert state(settings) == old
    assert bpy.data.colorspace.working_space_interop_id == "lin_p3d65_scene"
    print("BLENDER_COLOR_SPACE_UNSUPPORTED_PASS")


def negative_process(tmp, archive):
    # The built-in Blender 5.3 menu has only the three supported working
    # spaces. Copy its exact bundled OCIO config and make P3 the custom
    # scene-linear role in a completely separate test process.
    source = Path(bpy.utils.system_resource("DATAFILES", path="colormanagement"))
    assert (source / "config.ocio").is_file()
    config_dir = tmp / "unsupported-ocio"
    shutil.copytree(source, config_dir)
    config = config_dir / "config.ocio"
    text = config.read_text(encoding="utf-8")
    before = "  scene_linear: Linear Rec.709"
    assert text.count(before) == 1
    config.write_text(text.replace(before, "  scene_linear: Linear DCI-P3 D65"), encoding="utf-8")
    home = tmp / "unsupported-home"
    (home / "scripts").mkdir(parents=True)
    env = {**os.environ, "OCIO": str(config), "BLENDER_USER_RESOURCES": str(home),
           "BLENDER_USER_SCRIPTS": str(home / "scripts")}
    result = subprocess.run(
        [bpy.app.binary_path, "--background", "--factory-startup", "--threads", "1",
         "--python-exit-code", "1", "--python", str(Path(__file__).resolve()), "--",
         "--unsupported-probe", str(archive)],
        env=env, capture_output=True, text=True, timeout=45,
    )
    print(result.stdout)
    print(result.stderr)
    assert result.returncode == 0 and result.stdout.count("BLENDER_COLOR_SPACE_UNSUPPORTED_PASS") == 1


def run(tmp, lib_path):
    builder = runpy.run_path(str(Path(__file__).with_name("build_zip.py")))
    archive = builder["build_zip"](tmp / "reachin-color-space.zip", lib_path)
    install_zip(archive)
    from reachin_stockings import abi, color_space, materials, recipe
    assert Path(color_space.__file__).resolve().parent != Path(__file__).resolve().parent / "reachin_stockings"
    assert bpy.app.version >= (5, 3, 0)
    settings = bpy.context.scene.reachin_stockings
    assert tuple(settings.base_color_picker) == tuple(settings.base_color)
    assert settings.recipe_json == "" and settings.use_exact_recipe_json
    design = json.loads(recipe.default_recipe_json())
    design["textile"]["base_color"] = list(CORE_RGB["base_color"])
    design["export"].update(macro_resolution=256, micro_resolution=64)
    path = tmp / "canonical.rsk.json"
    path.write_text(json.dumps(design), encoding="utf-8")

    library = None
    if lib_path is not None:
        library, packaged, _ = abi.load_library()
        assert library and Path(packaged).read_bytes() == lib_path.read_bytes()

    baseline = native_baseline = None
    receipts = []
    for name, interop_id, matrix in SPACES:
        before_switch = state(settings)
        switch_space(name, interop_id)
        assert state(settings) == before_switch, ("working-space switch rewrote recipe", name)
        load_recipe(path, settings)
        before = state(settings)
        expected_core = tuple(f32(x) for x in CORE_RGB["base_color"])
        assert tuple(settings.base_color) == expected_core
        expected_picker = matrix_rgb(matrix, expected_core)
        near(tuple(settings.base_color_picker), expected_picker, 3e-6, name + " picker")
        assert state(settings) == before  # read never writes
        settings.base_color_picker = tuple(settings.base_color_picker)
        assert state(settings) == before  # no-op edit also never discards exact recipe
        error = 0.0
        for rgb in PROBE_COLORS:
            scene_rgb = color_space.core_rgb_to_scene_linear(rgb)
            error = max(error, near(scene_rgb, matrix_rgb(matrix, rgb), 3e-6, name))
            error = max(error, near(color_space.scene_linear_to_core_rgb(scene_rgb), rgb, 3e-6, name + " inverse"))
            if interop_id == color_space.CORE_RGB_SPACE:
                assert scene_rgb == rgb
        if interop_id != color_space.CORE_RGB_SPACE:
            reject_picker(settings, (1., 0., 0.))  # outside Rec.709, but valid in AP1/2020
        reject_picker(settings, (1.2, 0.2, 0.3))
        reject_picker(settings, (-0.1, 0.2, 0.3))
        settings.base_color_picker = color_space.core_rgb_to_scene_linear(CORE_RGB["coat_color"])
        near(tuple(settings.base_color), CORE_RGB["coat_color"], 3e-6, "edited canonical RGB")
        near(json.loads(settings.recipe_json)["textile"]["base_color"], CORE_RGB["coat_color"], 3e-6, "core recipe")
        assert not settings.use_exact_recipe_json and settings.base_color_error == ""
        stable = state(settings)
        for bad in ([1.2, 0.2, 0.3], [float("nan"), 0.2, 0.3], ["1", 0.2, 0.3], [True, 0.2, 0.3]):
            invalid = json.loads(json.dumps(design))
            invalid["textile"]["base_color"] = bad
            invalid_recipe(settings, tmp / "invalid.rsk.json", invalid)
            assert state(settings) == stable

        obj, bsdf, images, cap = synthetic_graph(materials, "OCIO_" + interop_id)
        for field, socket in SOCKETS.items():
            actual = tuple(bsdf.inputs[socket].default_value)
            expect = (*matrix_rgb(matrix, CORE_RGB[field]), 1.)
            near(actual, expect, 3e-6, name + " " + socket)
            if interop_id == color_space.CORE_RGB_SPACE:
                assert actual == tuple(f32(x) for x in (*CORE_RGB[field], 1.))
        assert cap["color_management"] == {"canonical_rgb": color_space.CORE_RGB_SPACE,
                                          "build_working_space": interop_id}
        if baseline is None:
            baseline = images
        else:
            assert images == baseline, (name, images, baseline)
        remove_synthetic(materials, obj)
        if library:
            # Invoke a real rebuild using the picker-authored canonical recipe first.
            native_generate(abi, color_space, settings, library, matrix)
            load_recipe(path, settings)
            # Exact-load input is bit-identical across all three profiles.
            native_tris, native_images = native_generate(abi, color_space, settings, library, matrix)
            if native_baseline is None:
                native_baseline = native_tris, native_images
            else:
                assert (native_tris, native_images) == native_baseline, (name, native_images)
        assert bpy.data.colorspace.working_space == name  # no production OCIO changes
        receipts.append({"working_space": name, "interop_id": interop_id, "max_rgb_error": error,
                         "identical_packed_and_pixel_hashes": len(images),
                         "native_triangles": native_baseline[0] if native_baseline else None})

    negative_process(tmp, archive)

    # A real file saved in wide gamut preserves core storage and exact JSON.
    switch_space("ACEScg", "lin_ap1_scene")
    load_recipe(path, settings)
    expected_state = state(settings)
    expected_picker = tuple(settings.base_color_picker)
    blend = tmp / "canonical-acescg.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    bpy.ops.wm.open_mainfile(filepath=str(blend))
    settings = bpy.context.scene.reachin_stockings
    assert bpy.data.colorspace.working_space_interop_id == "lin_ap1_scene"
    assert state(settings) == expected_state
    assert tuple(settings.base_color_picker) == expected_picker
    print("BLENDER_COLOR_SPACE_PASS", json.dumps({"profiles": receipts,
          "unsupported_space_rejected": True, "save_reopen_preserved": True,
          "native_library": library is not None}, sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path)
    parser.add_argument("--unsupported-probe", type=Path)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else [])
    if args.unsupported_probe:
        unsupported_probe(args.unsupported_probe)
    else:
        with tempfile.TemporaryDirectory(prefix="reachin-color-space-") as directory:
            run(Path(directory), args.lib.resolve() if args.lib else None)
