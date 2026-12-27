"""Issue 95 controlled material sweep on one neutral mannequin in Blender 5.3.

Run in a disposable Blender profile, as in render_cycles_optics.py.
This intentionally holds fit and camera fixed across material patches.
"""
import argparse
import json
import os
from pathlib import Path
import runpy
import sys
import tempfile

import bpy

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "tools")]
from render_cycles_optics import (BUNDLED_OBJ, FIXTURE_RECIPE, load_obj_z_up,
                                  make_camera, make_strip_light, setup_cycles, shader_tree)
from measure_dual_reference import load_scene


def measure(out, sample):
    """Fixed left-leg scanlines for this stage only. Subtract a matched zero-specular render."""
    import numpy as np
    from measure_dual_reference import highlight_rows

    def read(lane):
        image = bpy.data.images.load(str(out / f"{sample}-{lane}.exr"), check_existing=False)
        try:
            pixels = np.empty(len(image.pixels), dtype=np.float32)
            image.pixels.foreach_get(pixels)
            return pixels.reshape(480, 320, 4)[::-1]
        finally:
            bpy.data.images.remove(image)

    report = {}
    for lane in ("base", "rough", "turn", "isotropic", "flat", "uniform", "wide"):
        pixels = read(lane)
        ref = read("wide-zero" if lane == "wide" else "zero")
        delta = (pixels[:, :, :3] - ref[:, :, :3]) @ [0.2126, 0.7152, 0.0722]
        # Record every row from upper thigh through instep, including ambiguous peaks.
        track = []
        for y in range(100, 408):
            valid = (pixels[y, :154, 3] > 0.99) & (ref[y, :154, 3] > 0.99)
            profile = np.median(delta[y-4:y+5, :154], axis=0)
            smooth = np.convolve(profile, [0.25, 0.5, 0.25], mode="same")
            row = highlight_rows(smooth.tolist(), valid.tolist(), 154, 1)["rows"][0]
            row["y"] = y
            track.append(row)
        regions = {"track": track, "unresolved_y": [r["y"] for r in track if r["status"] != "single"]}
        for region, y in (("thigh", 128), ("knee", 207), ("calf", 275), ("instep", 397)):
            mask = (pixels[y, :154, 3] > 0.99) & (ref[y, :154, 3] > 0.99)
            # Keep row diagnostics and the 9-row median before horizontal filtering.
            strip = delta[y-4:y+5, :154]
            profile = np.median(strip, axis=0)
            raw = highlight_rows(strip.flatten().tolist(),
                                 (pixels[y-4:y+5, :154, 3] > 0.99).flatten().tolist(), 154, 9)
            regions[region] = dict(y=y, raw=raw, profile=profile.tolist(),
                                   mask=mask.tolist(), filtered=track[y-100])
        report[lane] = regions
    (out / f"{sample}-profiles.json").write_text(json.dumps(report, indent=2, allow_nan=False))
    # Relative links keep the review sheet usable alongside the scene-linear sources.
    cards = []
    for lane in ("base", "rough", "zero", "wide", "turn", "isotropic", "flat", "uniform", "near", "far"):
        name = f"{sample}-{lane}"
        cards.append(f'<figure><a href="{name}.exr"><img src="{name}.png" alt="{lane}"></a>'
                     f'<figcaption>{lane}</figcaption></figure>')
    (out / f"{sample}.html").write_text(
        f'<!doctype html><meta charset="utf-8"><title>{sample}</title>'
        '<style>body{background:#25272c;color:white;font:16px system-ui;margin:2em}'
        'main{display:flex;flex-wrap:wrap;gap:1em}figure{margin:0;text-align:center}'
        'img{background:#474953;max-width:100%}a{color:#9edbea}</style>'
        f'<h1>{sample} · Cycles</h1><p>Neutral mannequin · select a frame for linear EXR · '
        f'<a href="{sample}-profiles.json">profiles</a> · <a href="bare.png">bare</a></p>'
        f'<main>{"".join(cards)}</main>', encoding="utf-8")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    out = args.out.resolve()
    fixture, scene_hash = load_scene()
    os.environ.pop("REACHIN_FFI_LIB", None)
    with tempfile.TemporaryDirectory() as tmp:
        builder = runpy.run_path(str(HERE / "build_zip.py"))
        archive = builder["build_zip"](Path(tmp) / "reachin_stockings.zip", args.lib.resolve())
        assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True)
        bpy.ops.wm.read_factory_settings(use_empty=True)
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""
        out.mkdir(parents=True, exist_ok=False)
        scene = bpy.context.scene
        setup_cycles(scene, 320, 480, samples=128, raw=True)
        scene.render.film_transparent = True
        scene.camera = make_camera("Fixed", (0.28, -1.65, 0.50), (0, 0, 0.4), 55)
        key = make_strip_light("Strip", (-0.9, -1.1, 0.75), (0, 0, 0.45), 38, 0.14, 1.6)
        make_strip_light("Fill", (1.1, -0.7, 0.70), (0, 0, 0.45), 14)
        body = load_obj_z_up(BUNDLED_OBJ, "FixedBody")
        skin = bpy.data.materials.new("FixedSkin")
        bsdf = shader_tree(skin).nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = (0.52, 0.30, 0.22, 1)
        bsdf.inputs["Roughness"].default_value = 0.58
        body.data.materials.append(skin)
        settings = scene.reachin_stockings
        settings.body_mode = "BUNDLED_MANNEQUIN"
        settings.rebuild_material = True

        def render(label):
            scene.render.image_settings.file_format = "OPEN_EXR"
            scene.render.image_settings.color_depth = "32"
            scene.render.filepath = str(out / (label + ".exr"))
            bpy.ops.render.render(write_still=True)
            scene.render.image_settings.file_format = "PNG"
            scene.render.image_settings.color_depth = "8"
            scene.view_settings.view_transform = "AgX"
            bpy.data.images["Render Result"].save_render(str(out / (label + ".png")), scene=scene)
            scene.view_settings.view_transform = "Raw"

        render("bare")
        for sample in fixture["samples"]:
            design = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
            for section in ("textile", "industrial"):
                design[section].update(sample["recipe_patch"][section])
            design["silhouette"].update(cut_type="pantyhose", s_start=0.0, s_end=0.90, lace_welt=False)
            design["export"]["export_lods"] = False
            base = dict(design["textile"], anisotropy_override=0.85,
                        axis_rotation_override=0.0, specular_roughness_override=0.32,
                        specular_weight_override=1.0)
            for lane, patch in [
                ("base", {}), ("rough", {"specular_roughness_override": 0.65}),
                ("zero", {"specular_weight_override": 0.0}),
                ("turn", {"axis_rotation_override": 0.5}),
                ("isotropic", {"anisotropy_override": 0.0}),
                ("flat", {"micro_normal_override": 0.0}),
                ("uniform", {"roughness_variation_override": 0.0}),
            ]:
                label = sample["id"] + "-" + lane
                design["textile"] = base | patch
                source = out / (label + ".rsk.json")
                source.write_text(json.dumps(design, indent=2), encoding="utf-8")
                assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(source))
                settings.micro_knit_axis = True
                assert "FINISHED" in bpy.ops.reachin.generate_stocking()
                mat = settings.generated_bundled_object.data.materials[0]
                assert json.loads(mat["reachin_optics_capabilities"])["tangent_mode"] == "micro_knit_axis"
                render(label)
                if lane in ("base", "zero"):
                    key.data.size = 0.8
                    render(sample["id"] + ("-wide" if lane == "base" else "-wide-zero"))
                    key.data.size = 0.14
                if lane == "base":
                    old_location = scene.camera.location.copy()
                    for tag, scale in (("near", 0.62), ("far", 1.65)):
                        scene.camera.location = old_location * scale
                        scene.camera.location.z += 0.4 * (1 - scale)
                        render(sample["id"] + "-" + tag)
                    scene.camera.location = old_location
            measure(out, sample["id"])
        print("HIGHLIGHT_SWEEP_PASS", scene_hash, bpy.app.version_string)


if __name__ == "__main__":
    main()
