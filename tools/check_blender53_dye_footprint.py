"""Actual ordered source-grid dye integration -> CLI GLB -> Blender Cycles.

An opposed two-layer phase fixture has an analytic constant linear dye result.
The oracle is a different one-layer 1x1 PNG export, not the new filtering code.
Compare in two render resolutions with fixed geometry/light/material import and
A/B/A repeats. This is a bake alias correction, not optical or camera LOD.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import struct
import sys
import zlib

import bpy

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_blender53_managed_visual as view
from check_blender53_single_leg_dye import ROOT, imported, invoke
from test_blender_single_leg import jwrite, wardrobe_inputs


def png(directory, width, height, row):
    def chunk(tag, body):
        return (struct.pack(">I", len(body)) + tag + body
                + struct.pack(">I", zlib.crc32(tag + body)))

    assert len(row) == width
    data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + row) * height)) + chunk(b"IEND", b""))
    digest = hashlib.sha256(data).hexdigest()
    (directory / f"png-mask-v1-{digest}.png").write_bytes(data)
    return digest


def layer(name, color, mirror_u=False):
    key = {"id": name, "revision": 1}
    return {"id": name, "scope": "left", "enabled": True,
            "source": {"kind": "asset", "key": key}, "region": {"kind": "full"},
            "transform": {"offset": [0, 0], "scale": [1, 1], "rotation_deg": 0,
                          "mirror_u": mirror_u, "mirror_v": False,
                          "address": ["outside_zero", "outside_zero"]},
            "mask_gain": 1.0, "dye": {"color_linear_rgb": color, "weight": 1.0},
            "craft": "print", "craft_intensity": 0.0, "overlap": "over"}


def retained_doc(path, piece, sources):
    assets = [{"key": record["source"]["key"], "kind": "png_mask",
               "encoding": "linear_gray", "content_sha256": digest}
              for record, digest in sources]
    jwrite(path, {"version": 1, "piece_id": piece, "piece_scope": "both",
                  "assets": assets, "layers": [record for record, _ in sources]})


def compare_dirs(a, b):
    assert sorted(p.name for p in a.iterdir()) == sorted(p.name for p in b.iterdir())
    assert all(p.read_bytes() == (b / p.name).read_bytes() for p in a.iterdir())


def bundles(cli, baseline_cli, work):
    source = work / "source"
    source.mkdir()
    recipe = json.loads((ROOT / "validation/asset-v1/black.rsk.json").read_text())
    recipe["silhouette"].update(cut_type="over_knee", s_start=0.0, s_end=0.62, open_toe=False)
    recipe["pose"].update(mannequin="cc0_female_standard", preset="relaxed",
                          knee_bend=0.0, hip_shift=0.0, heel_arch=0.0, animate_walk=False)
    recipe["industrial"]["tension"]["contact"] = False
    recipe["export"].update(macro_resolution=256, micro_resolution=64, export_lods=True,
                            optics_v1=True, fit_basis="target_neutral", export_body_squish_morph=False)
    recipe_path = source / "recipe.json"
    jwrite(recipe_path, recipe)
    ns = "fixtures/dye-footprint"
    piece = ns + "/piece"
    product = json.loads(invoke(cli, "migrate-product", "--recipe", recipe_path, "--namespace", ns))
    wardrobe, overrides = wardrobe_inputs(product, piece, "left")
    wardrobe_path, override_path = source / "wardrobe.json", source / "overrides.json"
    jwrite(wardrobe_path, wardrobe)
    jwrite(override_path, overrides)
    hi = bytes((255, 0)) * 256
    first, second = png(source, 512, 256, hi), png(source, 512, 128, hi)
    white = png(source, 1, 1, b"\xff")
    braided, oracle = source / "paired.json", source / "oracle.json"
    retained_doc(braided, piece, [
        (layer("under", [0.125, 0.625, 0.25]), first),
        (layer("over", [0.75, 0.125, 0.625], mirror_u=True), second),
    ])
    retained_doc(oracle, piece, [(layer("exact-area-oracle", [0.4375, 0.375, 0.4375]), white)])
    command = ("single-leg", "--wardrobe", wardrobe_path, "--overrides", override_path)
    center, area, reference = (work / name for name in ("center", "area", "reference"))
    invoke(cli, *command, "--dye-layers", braided, "--out", center)
    invoke(cli, *command, "--dye-layers", braided, "--dye-filter", "area", "--out", area)
    invoke(cli, *command, "--dye-layers", oracle, "--out", reference)
    if baseline_cli:
        invoke(baseline_cli, *command, "--dye-layers", braided, "--out", work / "legacy-center")
        compare_dirs(center, work / "legacy-center")
        invoke(baseline_cli, *command, "--out", work / "legacy-plain")
        invoke(cli, *command, "--out", work / "plain")
        compare_dirs(work / "plain", work / "legacy-plain")
    for lod in range(3):
        name = f"stocking_lod{lod}.glb"
        assert (area / name).read_bytes() == (reference / name).read_bytes()
        assert (center / name).read_bytes() != (area / name).read_bytes()
    receipt = json.loads((area / "single_leg_manifest.json").read_text())["dye_layers"]
    assert receipt["dye_filter"]["common_cell_grid"] == [512, 256]
    assert receipt["dye_filter"]["cells_per_texel"] == [2, 1]
    return center, area, reference, receipt


def frame(package, work, name, resolution):
    scene, camera, sock, backing, graph, image = imported(package)
    view.WIDTH, view.HEIGHT = resolution
    scene.render.resolution_x, scene.render.resolution_y = resolution
    bpy.context.view_layer.update()
    surface = view.surface(sock)[2]
    masks = view.ray_masks(scene, camera, sock, backing)
    image_data = view.render(scene, work / f"{name}.exr")
    return image_data, surface, masks, graph, image


def compare(center, area, reference, receipt, work, resolution):
    centered, geometry, masks, graph, center_image = frame(center, work, "A-center", resolution)
    filtered, g, m, material, area_image = frame(area, work, "B-area", resolution)
    assert (g, m, material) == (geometry, masks, graph)
    assert area_image != center_image and area_image == receipt["base_color_png_sha256"]
    repeat, g, m, material, img = frame(center, work, "A-repeat", resolution)
    assert (g, m, material, img) == (geometry, masks, graph, center_image)
    assert centered == repeat
    exact, g, m, material, img = frame(reference, work, "oracle", resolution)
    assert (g, m, material, img) == (geometry, masks, graph, area_image)
    assert filtered == exact
    shell = masks["interior_shell"]
    signal = view.statistics([abs(view.luma(centered, i) - view.luma(exact, i)) for i in shell])
    background = max(abs(centered[4*i+c] - exact[4*i+c])
                     for i in masks["empty_background"] for c in range(3))
    assert signal["mean"] > 0.003 and background == 0.0, (signal, background)
    return {"resolution": resolution, "triangles": geometry["triangles"], "shell_pixels": len(shell),
            "center_vs_oracle_abs_linear_luma": signal, "area_vs_oracle_rgb_max": 0.0,
            "background_rgb_max": background, "repeat_rgb_max": 0.0}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--baseline-cli", type=Path)
    parser.add_argument("--work", type=Path, required=True)
    arg = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    assert bpy.app.version == (5, 3, 0), bpy.app.version
    work = arg.work.resolve()
    work.mkdir()
    center, area, reference, receipt = bundles(arg.cli.resolve(), arg.baseline_cli, work)
    checks = []
    for width, height in ((192, 256), (288, 384)):
        out = work / f"{width}x{height}"
        out.mkdir()
        checks.append(compare(center, area, reference, receipt, out, (width, height)))
    report = {"blender": bpy.app.version_string, "route": "standard glTF importer + Cycles CPU",
              "scope": "selected-leg ordered linear dye before production texture filtering, not camera LOD",
              "exact_glb_oracle_lods": 3, "dye_filter": receipt["dye_filter"],
              "untouched_baseline_executable_compared": arg.baseline_cli is not None,
              "frames": checks}
    jwrite(work / "receipt.json", report)
    print("BLENDER53_SINGLE_LEG_DYE_FOOTPRINT_PASS " + json.dumps(report, sort_keys=True, allow_nan=False))


if __name__ == "__main__":
    main()
