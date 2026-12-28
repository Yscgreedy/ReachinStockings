"""Installed static add-on and Cycles EXR smoke test for the optional 5.4 surface."""

import argparse
from array import array
import json
import math
import os
from pathlib import Path
import runpy
import sys

import bpy


def surface(material):
    output, = [n for n in material.node_tree.nodes if n.type == "OUTPUT_MATERIAL"]
    return output.inputs["Surface"].links[0].from_node


def generate(settings):
    assert "FINISHED" in bpy.ops.reachin.generate_stocking()
    obj = settings.generated_bundled_object
    assert len(obj.data.vertices) == 3164 and len(obj.data.polygons) == 5306
    return obj.data.materials[0]


def reject(settings, expected="requires Blender 5.4 Cycles"):
    old = settings.generated_bundled_object
    mesh, material = old.data, old.data.materials[0]
    count = len(bpy.data.materials)
    settings.surface_backend = "OPENPBR"
    try:
        generate(settings)
    except RuntimeError as exc:
        assert expected in str(exc), str(exc)
    else:
        raise AssertionError("Unexpected OpenPBR rebuild")
    assert settings.generated_bundled_object == old and old.data == mesh
    assert mesh.materials[0] == material and len(bpy.data.materials) == count


def render(path):
    scene = bpy.context.scene
    scene.render.filepath = str(path)
    assert "FINISHED" in bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(str(path), check_existing=False)
    try:
        pixels = array("f", [0]) * (4 * 64 * 64)
        assert tuple(image.size) == (64, 64)
        image.pixels.foreach_get(pixels)
        assert all(math.isfinite(x) for x in pixels)
        assert 0 < sum(pixels[3::4]) / 4096 < 1
        assert sum(pixels[0::4]) > 0
        return pixels
    finally:
        bpy.data.images.remove(image)


def stats(pixels):
    return [sum(pixels[i::4]) / 4096 for i in range(4)]


def run(lib, folder):
    os.environ.pop("REACHIN_FFI_LIB", None)
    folder.mkdir(parents=True, exist_ok=True)
    build = runpy.run_path(str(Path(__file__).with_name("build_zip.py")))["build_zip"]
    archive = build(folder / "reachin_stockings.zip", lib.resolve())
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True)
    assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
    scene = bpy.context.scene
    settings = scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    assert settings.surface_backend == "PRINCIPLED"
    assert bpy.data.colorspace.working_space_interop_id == "lin_rec709_scene"
    settings.micro_knit_axis = True
    scene.render.engine = "CYCLES"
    mat = generate(settings)
    assert surface(mat).bl_idname == "ShaderNodeBsdfPrincipled"
    obj = settings.generated_bundled_object
    obj.hide_render = True
    bpy.ops.mesh.primitive_plane_add(size=2)
    plane = bpy.context.object
    plane.name = "Coupon"
    plane.data.materials.append(mat)
    bpy.ops.object.camera_add(location=(0, 0, 3))
    scene.camera = bpy.context.object
    scene.camera.data.type = "ORTHO"
    scene.camera.data.ortho_scale = 1.6
    bpy.ops.object.light_add(type="AREA", location=(0.4, 0, 2))
    bpy.context.object.data.energy = 50
    scene.cycles.device = "CPU"
    scene.cycles.samples = 16
    scene.cycles.seed = 59
    scene.cycles.use_denoising = scene.cycles.use_adaptive_sampling = False
    scene.render.film_transparent = True
    scene.render.resolution_x = scene.render.resolution_y = 64
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "32"
    report = {"build": bpy.app.build_hash.decode(), "version": bpy.app.version_string}
    first = render(folder / "principled.exr")
    report["principled"] = stats(first)
    if bpy.app.version[:2] == (5, 3):
        reject(settings)
    else:
        scene.render.engine = "BLENDER_EEVEE"
        reject(settings)
        scene.render.engine = "CYCLES"
        from reachin_stockings import abi, openpbr
        node_type = openpbr.NODE
        try:
            openpbr.NODE = "ShaderNodeMissingOpenPBR"
            reject(settings, "lacks the standalone OpenPBR node")
        finally:
            openpbr.NODE = node_type
        required = openpbr.REQUIRED
        try:
            openpbr.REQUIRED = required + ("Missing Socket",)
            reject(settings, "Missing Socket")
        finally:
            openpbr.REQUIRED = required
        native = generate(settings)
        node = surface(native)
        assert node.bl_idname == "ShaderNodeBsdfOpenPBR"
        receipt = json.loads(native["reachin_optics_capabilities"])
        assert receipt["optics_mode"] == "optics_v1"
        assert receipt["tangent_mode"] == "micro_knit_axis"
        assert node.inputs["Transmission Weight"].default_value == 0
        assert node.inputs["Geometry Opacity"].links[0].from_socket.name == "Opacity"
        for name in ("Geometry Tangent", "Geometry Normal", "Specular Roughness",
                     "Specular Roughness Anisotropy", "Base Color", "Base Metalness"):
            assert node.inputs[name].is_linked, name
        assert math.isclose(node.inputs["Specular Weight"].default_value,
                            surface(mat).inputs["Specular IOR Level"].default_value * 2)
        lib_handle, _, _ = abi.load_library()
        with abi.generate_static_assets(lib_handle, obj.reachin_stockings.recipe_json) as assets:
            data = assets.material()
        for name in openpbr.FIELDS:
            requested = data[name.lower().replace(" ", "_")]
            value = node.inputs[name].default_value
            if isinstance(requested, list):
                assert all(math.isclose(x, y, abs_tol=1e-6) for x, y in zip(value, requested)), name
            else:
                assert math.isclose(value, requested, abs_tol=1e-6), name
        plane.data.materials[0] = native
        obj.hide_render = True
        second = render(folder / "openpbr.exr")
        report["openpbr"] = stats(second)
        report["optics_mode"] = receipt["optics_mode"]
        report["tangent_mode"] = receipt["tangent_mode"]
        report["material"] = receipt["engine_capabilities"]
        report["max_alpha_delta"] = max(abs(a-b) for a, b in zip(first[3::4], second[3::4]))
        # Cycles samples transparency even on constant-opacity surfaces.
        # Keep pointwise differences visible and test the image mean against
        # both a known constant and the matched Optics V1 baseline.
        report["mean_alpha_delta"] = abs(stats(first)[3] - stats(second)[3])
        assert report["mean_alpha_delta"] < 0.001
        report["constant_controls"] = {}
        for material, name in [(mat, "Alpha"), (native, "Geometry Opacity")]:
            plane.data.materials[0] = material
            sock = surface(material).inputs[name]
            original_value = sock.default_value
            source = sock.links[0].from_socket
            material.node_tree.links.remove(sock.links[0])
            sock.default_value = 0.25
            const = render(folder / (name + ".exr"))
            report["constant_controls"][name] = {
                "mean": stats(const)[3], "min": min(const[3::4]), "max": max(const[3::4]),
            }
            assert abs(stats(const)[3] - 0.25) < 0.001
            sock.default_value = original_value
            material.node_tree.links.new(source, sock)
        repeat = render(folder / "repeat.exr")
        assert repeat == second
        scene.cycles.samples = 256
        plane.data.materials[0] = mat
        high_a = render(folder / "principled_256.exr")
        plane.data.materials[0] = native
        high_b = render(folder / "openpbr_256.exr")
        scene.cycles.samples = 16
        report["samples_256"] = {
            "principled": stats(high_a), "openpbr": stats(high_b),
            "max_alpha_delta": max(abs(a-b) for a, b in zip(high_a[3::4], high_b[3::4])),
        }
        assert abs(stats(high_a)[3] - stats(high_b)[3]) < 0.001
        for name in ("Specular Weight", "Fuzz Weight", "Coat Weight"):
            socket = node.inputs[name]
            original = socket.default_value
            socket.default_value = 0.0 if original > 0.5 else 1.0
            changed = render(folder / (name.replace(" ", "_") + ".exr"))
            socket.default_value = original
            delta = sum(abs(a - b) for i, (a, b) in enumerate(zip(second, changed))
                        if i % 4 != 3) / (3 * 4096)
            report[name] = {"from": original, "mean_abs_rgb_change": delta}
            assert abs(stats(second)[3] - stats(changed)[3]) < 0.001 and delta > 1e-6, name
        blend = str(folder / "openpbr.blend")
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=blend)
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=blend)
        assert bpy.context.scene.reachin_stockings.surface_backend == "OPENPBR"
        saved = bpy.data.objects["Coupon"].data.materials[0]
        assert surface(saved).bl_idname == "ShaderNodeBsdfOpenPBR"
        reopened = render(folder / "reopened.exr")
        report["max_reopen_delta"] = max(abs(a-b) for a, b in zip(second, reopened))
        assert report["max_reopen_delta"] < 1e-5, report["max_reopen_delta"]
        settings = bpy.context.scene.reachin_stockings
        settings.surface_backend = "PRINCIPLED"
        assert surface(generate(settings)).bl_idname == "ShaderNodeBsdfPrincipled"
    (folder / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print("OPENPBR_SMOKE_PASS", {k: v for k, v in report.items() if k != "material"})


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    run(args.lib, args.out.resolve())
