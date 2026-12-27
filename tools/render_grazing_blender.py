"""Capture #100 planar grazing probes in an empty Cycles process."""

import argparse
import json
import sys
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
import render_optical_coupon_blender as coupon
from grazing_fixture import SAMPLES, cases, fixture, key
from measure_optical_coupon import CAPTURES, ROOT, measure


def run(out, samples, seed):
    if not 1 <= samples <= 2048 or not 0 <= seed <= 65535:
        raise ValueError("invalid samples or seed")
    scene_data, digest = fixture()
    f = scene_data
    out.mkdir(parents=True, exist_ok=False)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sys.path.insert(0, str(ROOT / "plugins/blender"))
    bpy.ops.preferences.addon_enable(module="reachin_stockings")
    from reachin_stockings import materials

    scene, cam, lamp = coupon.setup(f, seed, samples)
    scene.render.threads_mode = "AUTO"
    mats = {}
    for name, rgb in SAMPLES.items():
        f["synthetic_material"]["optics_rgb8"] = rgb
        mat, caps, _ = coupon.synthetic_stocking(scene, materials, f)
        if caps["optics_mode"] != "optics_v1":
            raise RuntimeError(caps)
        mats[name] = mat

    shapes, second = coupon.create_shapes(scene, f, mats["coupon"])
    for shape in shapes.values():
        shape.hide_render = True
    plane = shapes["plane"]
    card = coupon.plane(scene, "Gray", f["flat_side_m"], 0)
    gray, diffuse = coupon.node_material("Gray", "ShaderNodeBsdfDiffuse")
    diffuse.inputs["Color"].default_value = (f["reference_gray_albedo_linear"],) * 3 + (1.0,)
    card.data.materials.append(gray)
    # At 85 degrees the center ray intersects Z=-0.82 near X=9.37 m.
    backdrop = coupon.plane(scene, "Backdrop", 32, f["backplane_z_m"])
    bg, emission = coupon.node_material("Camera only", "ShaderNodeEmission")
    backdrop.data.materials.append(bg)
    bg.cycles.emission_sampling = "NONE"
    for kind in ("diffuse", "glossy", "transmission", "volume_scatter", "shadow"):
        setattr(backdrop, "visible_" + kind, False)
    writer, item, _weighted = coupon.enable_glossy_pass(scene, out)
    if (
        bpy.data.colorspace.working_space_interop_id != "lin_rec709_scene"
        or item.format.linear_colorspace_settings.name != "Linear Rec.709"
        or scene.render.image_settings.linear_colorspace_settings.name != "Linear Rec.709"
    ):
        raise ValueError("expected linear Rec.709")
    size = (f["resolution"],) * 2
    extent = f["center_roi_half_width_px"]
    rows = {}
    cache = {}
    for case in cases():
        name, axis, view, light, layers = case
        az = 0 if axis == "u" else 90
        coupon.locate(cam, view, az, f["camera_distance_m"])
        coupon.locate(lamp, light, az, f["light_distance_m"])
        plane.data.materials[0] = mats[name]
        path = out / key(case)
        path.mkdir()
        writer.directory = str(path)
        row = {"files": {}, "camera_m": list(cam.location), "light_m": list(lamp.location)}
        for channel in CAPTURES:
            # Bare plates and gray are shared only within an identical camera/light/seed.
            cache_key = (axis, view, light, channel)
            if cache_key in cache:
                row[channel], row["files"][channel] = cache[cache_key]
                continue
            sample = channel in ("black", "white")
            plane.hide_render = not sample
            second.hide_render = not (sample and layers == 2)
            card.hide_render = channel != "gray"
            emission.inputs["Strength"].default_value = float(channel in ("white", "bare_white"))
            writer.mute = channel != "black"
            dest = path / (channel + ".exr")
            scene.render.filepath = str(dest)
            bpy.ops.render.render(write_still=True)
            row[channel] = coupon.rgb(dest, extent, expected_size=size)
            row["files"][channel] = str(dest.relative_to(out))
            if not sample:
                cache[cache_key] = row[channel], row["files"][channel]
            if channel == "black":
                (glossy,) = path.glob("glossy_direct_black_*.exr")
                row["glossy_direct_black"] = coupon.rgb(
                    glossy, extent, weighted=True, expected_size=size
                )
                row["files"]["glossy_direct_black"] = str(glossy.relative_to(out))
        measure(row, key(case))
        rows[key(case)] = row
    receipt = {
        "fixture": digest,
        "host": "cycles",
        "version": bpy.app.version_string,
        "adapter": coupon.get_digest(Path(__file__)),
        "samples": samples,
        "seed": seed,
        "exposure": scene.view_settings.exposure,
        "space": "linear_rec709",
        "rows": rows,
    }
    (out / "cycles.json").write_text(json.dumps(receipt, allow_nan=False, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--samples", type=int, default=32)
    parser.add_argument("--seed", type=int, required=True)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1 :])
    run(args.out.resolve(), args.samples, args.seed)
