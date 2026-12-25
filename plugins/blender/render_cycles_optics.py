"""Background Cycles optical verification and render script for Issue #66.

Run with an isolated BLENDER_USER_RESOURCES directory:
  TMP=$(mktemp -d)
  BLENDER_USER_RESOURCES="$TMP" blender --background --factory-startup --python-exit-code 1 \
    --python plugins/blender/render_cycles_optics.py -- \
    --lib target/release/libreachin_ffi.dylib \
    --out target/blender-cycles-optics
  rm -rf "$TMP"
"""

from __future__ import annotations

import argparse
import json
import math
import runpy
import sys
import tempfile
from pathlib import Path

import bpy
from mathutils import Vector

REPO_ROOT = Path(__file__).resolve().parents[2]
FIXTURE_RECIPE = REPO_ROOT / "validation" / "asset-v1" / "black.rsk.json"
BUNDLED_OBJ = REPO_ROOT / "crates" / "reachin-body" / "assets" / "mannequins" / "cc0_female_lower.obj"

# #60 calf sample pixel (top-left origin in 512x512 map)
CALF_PX = (223, 405)
TEX_RES = 512


def load_obj_z_up(path: Path, name: str) -> bpy.types.Object:
    verts = []
    faces = []
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "v":
            x, y, z = map(float, parts[1:4])
            verts.append((x, -z, y))
        elif parts[0] == "f":
            faces.append(tuple(int(p.split("/")[0]) - 1 for p in parts[1:]))
    mesh = bpy.data.meshes.new(f"{name}_Mesh")
    mesh.from_pydata(verts, [], faces)
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def setup_cycles(scene: bpy.types.Scene, width: int, height: int, samples: int, raw: bool = False) -> None:
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.use_denoising = False
    scene.cycles.transparent_max_bounces = 8
    scene.render.resolution_x = width
    scene.render.resolution_y = height
    scene.render.resolution_percentage = 100
    scene.view_settings.exposure = 0.0
    if raw:
        scene.view_settings.view_transform = "Raw"
        scene.render.image_settings.file_format = "OPEN_EXR"
        scene.render.image_settings.color_depth = "32"
        scene.render.image_settings.color_mode = "RGBA"
    else:
        scene.view_settings.view_transform = "AgX"
        scene.render.image_settings.file_format = "PNG"
        scene.render.image_settings.color_mode = "RGBA"


def make_camera(name: str, location: tuple[float, float, float], target: tuple[float, float, float], lens: float = 50.0) -> bpy.types.Object:
    cam_data = bpy.data.cameras.new(name)
    cam_data.lens = lens
    cam_obj = bpy.data.objects.new(name, cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    cam_obj.location = Vector(location)
    direction = Vector(target) - cam_obj.location
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    return cam_obj


def make_strip_light(name: str, location: tuple[float, float, float], target: tuple[float, float, float], energy: float, size_x: float = 0.35, size_y: float = 1.6) -> bpy.types.Object:
    ld = bpy.data.lights.new(name, type="AREA")
    ld.shape = "RECTANGLE"
    ld.size = size_x
    ld.size_y = size_y
    ld.energy = energy
    lo = bpy.data.objects.new(name, ld)
    bpy.context.scene.collection.objects.link(lo)
    lo.location = Vector(location)
    lo.rotation_euler = (Vector(target) - lo.location).to_track_quat("-Z", "Y").to_euler()
    return lo


def read_center_linear_rgb(exr_path: Path) -> tuple[float, float, float]:
    img = bpy.data.images.load(str(exr_path), check_existing=False)
    try:
        w, h = img.size
        buf = [0.0] * (w * h * 4)
        img.pixels.foreach_get(buf)
        r = g = b = 0.0
        n = 0
        for y in range(h // 2 - 4, h // 2 + 4):
            for x in range(w // 2 - 4, w // 2 + 4):
                i = (y * w + x) * 4
                r += buf[i]
                g += buf[i + 1]
                b += buf[i + 2]
                n += 1
        return (r / n, g / n, b / n)
    finally:
        bpy.data.images.remove(img)


def measure_optics_v1_transmittance(
    tmp: Path,
    optics_img: bpy.types.Image,
    fresnel_beta: float,
    angle_deg: float,
) -> float:
    """Measure pure Cycles linear transmittance of the Reachin Optics V1 node group."""
    from reachin_stockings import materials

    scene = bpy.data.scenes.new(f"OpticsProbe_{int(angle_deg)}")
    prev_scene = bpy.context.window.scene if bpy.context.window else bpy.context.scene
    if bpy.context.window:
        bpy.context.window.scene = scene
    setup_cycles(scene, 64, 64, samples=16, raw=True)

    world = bpy.data.worlds.new(f"ProbeWorld_{int(angle_deg)}")
    scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Color"].default_value = (1.0, 1.0, 1.0, 1.0)
        bg.inputs["Strength"].default_value = 1.0

    # Flat plane facing +Z with UV pinned directly to the center of CALF_PX (223, 405).
    u = (CALF_PX[0] + 0.5) / TEX_RES
    v_blender = 1.0 - (CALF_PX[1] + 0.5) / TEX_RES
    mesh = bpy.data.meshes.new(f"Coupon_{int(angle_deg)}")
    mesh.from_pydata([(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    uv_layer.data.foreach_set("uv", [u, v_blender] * 4)
    mesh.update()
    plane = bpy.data.objects.new(f"Coupon_{int(angle_deg)}", mesh)
    scene.collection.objects.link(plane)

    mat = bpy.data.materials.new(f"ProbeMat_{int(angle_deg)}")
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()
    out_n = nodes.new("ShaderNodeOutputMaterial")
    mix_n = nodes.new("ShaderNodeMixShader")
    trans_n = nodes.new("ShaderNodeBsdfTransparent")
    trans_n.inputs["Color"].default_value = (1.0, 1.0, 1.0, 1.0)
    black_n = nodes.new("ShaderNodeEmission")
    black_n.inputs["Color"].default_value = (0.0, 0.0, 0.0, 1.0)
    black_n.inputs["Strength"].default_value = 0.0
    uv_n = nodes.new("ShaderNodeUVMap")
    uv_n.uv_map = "UVMap"
    og = materials._ensure_optics_v1_group(f"ProbeOptics_{int(angle_deg)}", optics_img)
    og_n = nodes.new("ShaderNodeGroup")
    og_n.node_tree = og
    og_n.inputs["Fresnel Beta"].default_value = fresnel_beta
    og_n.inputs["Min Cosine"].default_value = 0.09
    links.new(uv_n.outputs["UV"], og_n.inputs["UV"])
    links.new(og_n.outputs["Opacity"], mix_n.inputs["Fac"])
    links.new(trans_n.outputs["BSDF"], mix_n.inputs[1])
    links.new(black_n.outputs["Emission"], mix_n.inputs[2])
    links.new(mix_n.outputs["Shader"], out_n.inputs["Surface"])
    plane.data.materials.append(mat)

    rad = math.radians(angle_deg)
    cam = make_camera(
        f"ProbeCam_{int(angle_deg)}",
        (2.0 * math.sin(rad), 0.0, 2.0 * math.cos(rad)),
        (0.0, 0.0, 0.0),
        lens=85.0,
    )
    scene.collection.objects.unlink(cam) if cam.name in scene.collection.objects else None
    scene.collection.objects.link(cam)
    scene.camera = cam

    exr_path = tmp / f"optics_v1_{int(angle_deg)}.exr"
    scene.render.filepath = str(exr_path)
    with bpy.context.temp_override(scene=scene):
        bpy.ops.render.render(write_still=True)
    rgb = read_center_linear_rgb(exr_path)
    if bpy.context.window and prev_scene and prev_scene.name in bpy.data.scenes:
        bpy.context.window.scene = prev_scene
    bpy.data.scenes.remove(scene)
    return float(rgb[0])


def measure_principled_specular_coupon(
    tmp: Path,
    mat: bpy.types.Material,
    label: str,
) -> float:
    """Measure linear Cycles specular reflection of the addon-built Principled BSDF at -30/+30 deg."""
    scene = bpy.data.scenes.new(f"SpecProbe_{label}")
    setup_cycles(scene, 64, 64, samples=16, raw=True)
    world = bpy.data.worlds.new(f"SpecWorld_{label}")
    scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Strength"].default_value = 0.0

    u = (CALF_PX[0] + 0.5) / TEX_RES
    v_blender = 1.0 - (CALF_PX[1] + 0.5) / TEX_RES
    mesh = bpy.data.meshes.new(f"SpecCoupon_{label}")
    mesh.from_pydata([(-0.5, -0.5, 0), (0.5, -0.5, 0), (0.5, 0.5, 0), (-0.5, 0.5, 0)], [], [(0, 1, 2, 3)])
    uv_layer = mesh.uv_layers.new(name="UVMap")
    uv_layer.data.foreach_set("uv", [u, v_blender] * 4)
    mesh.update()
    plane = bpy.data.objects.new(f"SpecCoupon_{label}", mesh)
    plane.data.materials.append(mat)
    scene.collection.objects.link(plane)

    cam_rad = math.radians(-30.0)
    light_rad = math.radians(30.0)
    cam = make_camera(
        f"SpecCam_{label}",
        (1.5 * math.sin(cam_rad), 0.0, 1.5 * math.cos(cam_rad)),
        (0.0, 0.0, 0.0),
        lens=85.0,
    )
    scene.collection.objects.unlink(cam) if cam.name in scene.collection.objects else None
    scene.collection.objects.link(cam)
    scene.camera = cam

    ld = bpy.data.lights.new(f"SpecLight_{label}", type="AREA")
    ld.size = 0.5
    ld.energy = 25.0
    lo = bpy.data.objects.new(f"SpecLight_{label}", ld)
    lo.location = Vector((2.0 * math.sin(light_rad), 0.0, 2.0 * math.cos(light_rad)))
    lo.rotation_euler = (Vector((0.0, 0.0, 0.0)) - lo.location).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(lo)

    exr_path = tmp / f"spec_{label}.exr"
    scene.render.filepath = str(exr_path)
    with bpy.context.temp_override(scene=scene):
        bpy.ops.render.render(write_still=True)
    rgb = read_center_linear_rgb(exr_path)
    bpy.data.scenes.remove(scene)
    return float(0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2])


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)

    lib_path = args.lib.resolve()
    out_dir = args.out.resolve()
    if out_dir.exists():
        raise FileExistsError(f"Output directory already exists: {out_dir}")

    builder = runpy.run_path(str(Path(__file__).resolve().parent / "build_zip.py"))
    with tempfile.TemporaryDirectory() as tmpdir:
        tmp = Path(tmpdir)
        zip_path = builder["build_zip"](tmp / "reachin_stockings.zip", lib_path)
        assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(zip_path), overwrite=True)
        bpy.ops.wm.read_factory_settings(use_empty=True)
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = str(lib_path)

        from reachin_stockings import abi, materials

        loaded_lib, _, lib_info = abi.load_library(str(lib_path))

        # Scene setup with user-owned lights, skin material, and backdrop
        scene = bpy.context.scene
        setup_cycles(scene, 256, 384, samples=16, raw=False)
        cam = make_camera("RenderCam", (0.28, -1.65, 0.50), (0.0, 0.0, 0.40), lens=55.0)
        scene.camera = cam
        l_light = make_strip_light("UserStripLightL", (-0.9, -1.1, 0.75), (0.0, 0.0, 0.45), 140.0)
        r_light = make_strip_light("UserStripLightR", (1.1, -0.7, 0.70), (0.0, 0.0, 0.45), 95.0)
        l_energy_before = float(l_light.data.energy)
        r_energy_before = float(r_light.data.energy)

        body = load_obj_z_up(BUNDLED_OBJ, "UserMannequin")
        skin_mat = bpy.data.materials.new("UserSkinMat")
        skin_bsdf = skin_mat.node_tree.nodes.get("Principled BSDF")
        skin_bsdf.inputs["Base Color"].default_value = (0.76, 0.54, 0.42, 1.0)
        skin_bsdf.inputs["Roughness"].default_value = 0.58
        body.data.materials.append(skin_mat)

        # Generate low-gloss black sheer stocking on bundled #60 mannequin directly from ABI
        # (no Studio, no GLB), while keeping UserMannequin's skin material & user lights untouched.
        settings = scene.reachin_stockings
        settings.body_mode = "BUNDLED_MANNEQUIN"
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(FIXTURE_RECIPE))
        settings.use_exact_recipe_json = False
        settings.oiliness = 0.08
        settings.sheen = 0.25
        settings.rebuild_material = True
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()

        stock_obj = settings.generated_bundled_object
        mat = stock_obj.data.materials[0]
        assert mat is not None and mat.get("reachin_managed")
        assert l_light.data.energy == l_energy_before and r_light.data.energy == r_energy_before
        assert body.data.materials[0] == skin_mat

        caps_low = json.loads(mat["reachin_optics_capabilities"])
        assert caps_low["optics_mode"] == "optics_v1"
        assert caps_low["tangent_mode"] == "uv_tangent_anisotropic"
        assert caps_low["normal_mode"] == "layered_macro_micro"
        assert abs(caps_low["micro_normal_scale"][0] - 96.0) < 1e-4

        # Verify packed image colorspaces & exact OpticsV1 calf pixel (223, 405)
        optics_img = bpy.data.images[f"{mat.name}_OpticsV1"]
        base_img = bpy.data.images[f"{mat.name}_BaseColor"]
        assert base_img.colorspace_settings.name == "sRGB"
        assert optics_img.colorspace_settings.name == "Non-Color"
        assert optics_img.packed_file is not None
        assert bpy.data.images[f"{mat.name}_ORM"].colorspace_settings.name == "Non-Color"
        assert bpy.data.images[f"{mat.name}_Normal"].colorspace_settings.name == "Non-Color"
        assert bpy.data.images[f"{mat.name}_MicroDetail_Normal"].colorspace_settings.name == "Non-Color"

        px_y = TEX_RES - 1 - CALF_PX[1]
        px_i = (px_y * TEX_RES + CALF_PX[0]) * 4
        calf_u8 = [round(float(optics_img.pixels[px_i + c]) * 255.0) for c in range(3)]
        expected_calf = [121, 66, 0]
        for c in range(3):
            assert abs(calf_u8[c] - expected_calf[c]) <= 1, f"calf OpticsV1 {calf_u8} vs {expected_calf}"

        out_dir.mkdir(parents=True, exist_ok=True)
        low_png = out_dir / "01-black-low-gloss.png"
        scene.render.filepath = str(low_png)
        bpy.ops.render.render(write_still=True)
        low_spec_luma = measure_principled_specular_coupon(tmp, mat, "low_gloss")

        # Measure Cycles Optics V1 linear transmittance vs #62 CPU reference
        calf_lin = tuple(v / 255.0 for v in calf_u8)
        fresnel_beta = float(caps_low["fresnel_beta"])
        occlusion_table = []
        for angle_deg in (0.0, 60.0, 75.0):
            ndotv = math.cos(math.radians(angle_deg))
            cpu_t = 1.0 - abi.eval_opacity_v1(loaded_lib, calf_lin, 0.0, ndotv, fresnel_beta)
            cyc_t = measure_optics_v1_transmittance(tmp, optics_img, fresnel_beta, angle_deg)
            err = abs(cyc_t - cpu_t)
            assert err <= 0.015, f"Optics V1 {angle_deg} deg: cycles={cyc_t:.4f} vs cpu={cpu_t:.4f}"
            occlusion_table.append(
                {
                    "angle_deg": angle_deg,
                    "ndotv": ndotv,
                    "cpu_transmittance": cpu_t,
                    "cycles_transmittance": cyc_t,
                    "abs_error": err,
                }
            )
        assert occlusion_table[0]["cycles_transmittance"] > occlusion_table[1]["cycles_transmittance"] > occlusion_table[2]["cycles_transmittance"]

        # Rebuild in place with high-gloss black sheer (zero duplicate materials)
        mat_count_before = len([m for m in bpy.data.materials if m.get("reachin_managed")])
        settings.oiliness = 0.85
        settings.sheen = 0.75
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        mat_count_after = len([m for m in bpy.data.materials if m.get("reachin_managed")])
        assert mat_count_after == mat_count_before == 1
        high_png = out_dir / "02-black-high-gloss.png"
        scene.render.filepath = str(high_png)
        bpy.ops.render.render(write_still=True)
        high_spec_luma = measure_principled_specular_coupon(tmp, mat, "high_gloss")
        assert high_spec_luma > low_spec_luma, f"Expected high gloss ({high_spec_luma}) > low gloss ({low_spec_luma})"

        # #62 CPU filament reference comparison at -30 / +30 deg
        view_tbn = (-0.5, 0.0, math.sqrt(0.75))
        light_tbn = (0.5, 0.0, math.sqrt(0.75))
        cpu_low = abi.sample_filament_from_v1(loaded_lib, tuple(calf_u8), 1.54, 0.435, 0.048, 0.0, view_tbn, light_tbn)
        cpu_high = abi.sample_filament_from_v1(loaded_lib, tuple(calf_u8), 1.54, 0.25, 0.048, 0.0, view_tbn, light_tbn)

        # Save & reopen .blend check
        mat_name = mat.name
        blend_path = tmp / "optics_cycles.blend"
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(blend_path))
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(blend_path))
        reopened_mat = bpy.data.materials[mat_name]
        reopened_opt = bpy.data.images[f"{mat_name}_OpticsV1"]
        assert reopened_opt.packed_file is not None
        assert reopened_opt.colorspace_settings.name == "Non-Color"
        bsdf_re = next(n for n in reopened_mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        assert bsdf_re.inputs["Alpha"].is_linked
        assert bsdf_re.inputs["Normal"].is_linked

        # Missing-channel degradation checks
        reopened_stock = bpy.data.objects["ReachinStocking_Bundled"]
        dummy_mat = {"base_color": [0.05, 0.05, 0.06], "specular_roughness_anisotropy": 0.65, "specular_ior": 1.54}
        _, deg_no_tan = materials.build_or_update_stocking_material(
            reopened_stock, dummy_mat, {"texture_resolution": 512}, textures={}, has_tangents=False
        )
        assert deg_no_tan["optics_mode"] == "scalar_opacity_fallback"
        assert deg_no_tan["tangent_mode"] == "isotropic_fallback_no_tangents"
        assert deg_no_tan["normal_mode"] == "mesh_normals_only"
        assert deg_no_tan["displacement_mode"] == "none"

        # Static alpha fallback check when optics_v1 is disabled
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = str(lib_path)
        bpy.context.scene.reachin_stockings.body_mode = "BUNDLED_MANNEQUIN"
        bpy.context.scene.reachin_stockings.optics_v1 = False
        bpy.context.scene.reachin_stockings.rebuild_material = True
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        fallback_caps = json.loads(reopened_stock.data.materials[0]["reachin_optics_capabilities"])
        assert fallback_caps["optics_mode"] == "static_alpha_fallback"

        report = {
            "schema": "reachin.blender-cycles-optics.v1",
            "blender_version": bpy.app.version_string,
            "core_abi": lib_info,
            "render_settings": {"engine": "CYCLES", "device": "CPU", "samples": 16, "resolution": [256, 384]},
            "calf_pixel": list(CALF_PX),
            "calf_optics_v1_rgb8": calf_u8,
            "micro_normal_scale": caps_low["micro_normal_scale"],
            "occlusion_vs_cpu": occlusion_table,
            "gloss_response": {
                "low_gloss_cycles_linear_luma": low_spec_luma,
                "high_gloss_cycles_linear_luma": high_spec_luma,
                "high_over_low_ratio": high_spec_luma / max(low_spec_luma, 1e-8),
                "cpu_filament_low": cpu_low,
                "cpu_filament_high": cpu_high,
                "note": "Cycles uses Principled BSDF (GGX/Aniso) rather than the cylindrical filament_lobe; absolute reflectance scale differs while monotonic gloss trend matches.",
            },
            "degradation_checks": {
                "no_tangents_no_textures": deg_no_tan,
                "optics_v1_disabled": fallback_caps["optics_mode"],
            },
            "unsupported_or_approximated": caps_low["unsupported_or_approximated"],
        }
        (out_dir / "cycles_optics_report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    print(
        f"BLENDER_CYCLES_OPTICS_PASS blender={bpy.app.version_string} "
        f"calf_rgb8={calf_u8} low_spec={low_spec_luma:.5f} high_spec={high_spec_luma:.5f} "
        f"T0={occlusion_table[0]['cycles_transmittance']:.4f} "
        f"T60={occlusion_table[1]['cycles_transmittance']:.4f} "
        f"T75={occlusion_table[2]['cycles_transmittance']:.4f}"
    )


if __name__ == "__main__":
    main()
