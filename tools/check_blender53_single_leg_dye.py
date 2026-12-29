"""Actual retained PNG -> CLI -> single-leg GLB -> stock Blender 5.3 Cycles.

No custom stocking nodes. Same neutral geometry, uncalibrated backing,
camera and lights for each A/B/reopen. This is not a photo similarity test.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import zlib

import bpy

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from check_blender53_managed_visual import (
    luma, only_stocking, ray_masks, read_bundled_body, render, setup_scene, statistics, surface,
)
from test_blender_single_leg import jwrite, wardrobe_inputs

ROOT = HERE.parent


def invoke(cli, *args):
    process = subprocess.run([str(cli), *map(str, args)], check=False, text=True,
                             capture_output=True, timeout=120)
    assert process.returncode == 0, (process.args, process.stdout, process.stderr)
    return process.stdout


def small_png(path):
    def chunk(tag, body):
        return (struct.pack(">I", len(body)) + tag + body
                + struct.pack(">I", zlib.crc32(tag + body)))
    rows = b"\0" + bytes((239, 48, 20, 255, 45, 180, 110, 200))
    rows += b"\0" + bytes((20, 75, 201, 50, 194, 194, 194, 0))
    data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    path.write_bytes(data)
    return hashlib.sha256(data).hexdigest()


def bundle(cli, baseline_cli, work, side):
    source = work / ("source-" + side)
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
    ns = "fixtures/single-leg-dye-" + side
    piece = ns + "/piece"
    product = json.loads(invoke(cli, "migrate-product", "--recipe", recipe_path, "--namespace", ns))
    wardrobe, overrides = wardrobe_inputs(product, piece, side)
    wardrobe_path, override_path = source / "wardrobe.json", source / "overrides.json"
    jwrite(wardrobe_path, wardrobe)
    jwrite(override_path, overrides)
    raw_mask = source / "fixture-mask.png"
    digest = small_png(raw_mask)
    key = {"id": ns + "/mask", "revision": 1}
    layers = {"version": 1, "piece_id": piece, "piece_scope": "both", "assets": [
        {"key": key, "kind": "png_mask", "encoding": "linear_alpha", "content_sha256": digest}],
        "layers": [
            {"id": "actual-dye", "scope": side, "enabled": True,
             "source": {"kind": "asset", "key": key}, "region": {"kind": "full"},
             "transform": {"offset": [0, 0], "scale": [1, 1], "rotation_deg": 0,
                           "mirror_u": side == "right", "mirror_v": False,
                           "address": ["outside_zero", "outside_zero"]},
             "mask_gain": 1.0, "dye": {"color_linear_rgb": [0.58, 0.07, 0.30], "weight": 1.0},
             "craft": "print", "craft_intensity": 0.0, "overlap": "over"}]}
    authored_layers = source / "layers.json"
    jwrite(authored_layers, layers)
    retained = work / ("retained-" + side)
    invoke(cli, "pattern-layers", "--input", authored_layers, "--png", digest, raw_mask, "--out", retained)
    raw_mask.unlink()
    authored_layers.unlink()
    commands = ("single-leg", "--wardrobe", wardrobe_path, "--overrides", override_path)
    old, new = (work / (side + name) for name in ("-uniform", "-dye"))
    invoke(cli, *commands, "--out", old)
    if baseline_cli:
        legacy = work / (side + "-baseline-executable")
        invoke(baseline_cli, *commands, "--out", legacy)
        assert sorted(p.name for p in old.iterdir()) == sorted(p.name for p in legacy.iterdir())
        assert all(p.read_bytes() == (legacy / p.name).read_bytes() for p in old.iterdir())
    invoke(cli, *commands, "--dye-layers", retained / "layers.json", "--out", new)
    manifest = json.loads((new / "single_leg_manifest.json").read_text())
    receipt = manifest["dye_layers"]
    assert receipt["selected_side"] == side and receipt["nonzero_dye_texels_in_cut_rows"] > 5000
    assert receipt["resources"] == [{"file": f"png-mask-v1-{digest}.png", "sha256": digest}]
    return old, new, receipt


def material_graph(material):
    tree = material.node_tree
    bsdf, = [n for n in tree.nodes if n.bl_idname == "ShaderNodeBsdfPrincipled"]
    base, = bsdf.inputs["Base Color"].links
    assert base.from_node.bl_idname == "ShaderNodeTexImage"
    image = base.from_node.image
    assert image.packed_file and tuple(image.size) == (256, 256)
    assert image.colorspace_settings.interop_id in ("srgb_rec709_scene", "srgb_rec709_display")
    links = sorted((l.from_node.bl_idname, l.from_socket.identifier,
                    l.to_node.bl_idname, l.to_socket.identifier) for l in tree.links)
    return links, hashlib.sha256(image.packed_file.data).hexdigest()


def imported(package):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(package / "stocking_lod0.glb"))
    obj, material = only_stocking()
    obj.name = "Production single-leg hosiery"
    graph, image = material_graph(material)
    body = read_bundled_body()
    scene, camera, _ = setup_scene()
    return scene, camera, obj, body, graph, image


def validate(work, old, new, side, receipt):
    scene, cam, sock, body, old_graph, old_image = imported(old)
    geometry = surface(sock)[2]
    regions = ray_masks(scene, cam, sock, body)
    baseline = render(scene, work / (side + "-uniform.exr"))

    scene, cam, sock, body, graph, image = imported(new)
    assert graph == old_graph and image != old_image
    assert image == receipt["base_color_png_sha256"]
    assert surface(sock)[2] == geometry
    assert ray_masks(scene, cam, sock, body) == regions
    assert "FINISHED" in bpy.ops.file.pack_all()
    path = work / (side + "-dye.blend")
    assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(path))
    changed = render(scene, work / (side + "-dye.exr"))

    assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(path))
    sock = bpy.context.scene.objects["Production single-leg hosiery"]
    mat, = sock.data.materials
    assert material_graph(mat) == (graph, image)
    assert surface(sock)[2] == geometry
    repeated = render(bpy.context.scene, work / (side + "-reopen.exr"))
    shell, background = regions["interior_shell"], regions["empty_background"]
    diff = statistics([abs(luma(changed, i) - luma(baseline, i)) for i in shell])
    bg = max(abs(changed[4*i+c] - baseline[4*i+c]) for i in background for c in range(3))
    reopen = max(abs(x-y) for x, y in zip(changed, repeated))
    assert diff["mean"] > .003, diff
    assert bg == 0.0 and reopen == 0.0, (bg, reopen)
    return {"triangles": geometry["triangles"], "geometry_sha256": geometry["sha256"],
            "shell_pixels": len(shell), "dye_texels": receipt["nonzero_dye_texels_in_cut_rows"],
            "abs_linear_luma_delta": diff, "empty_background_max_rgb_delta": bg,
            "packed_reopen_max_delta": reopen, "base_color_sha256": [old_image, image]}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--baseline-cli", type=Path)
    parser.add_argument("--work", type=Path, required=True)
    a = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    assert bpy.app.version == (5, 3, 0), bpy.app.version
    work = a.work.resolve()
    work.mkdir()
    checks = {}
    for side in ("left", "right"):
        old, new, receipt = bundle(a.cli.resolve(), a.baseline_cli, work, side)
        checks[side] = validate(work, old, new, side, receipt)
    report = {"blender": bpy.app.version_string, "route": "standard glTF importer + Cycles CPU",
              "scope": "actual selected-leg base-color dye; no host parity or photo similarity claim",
              "untouched_baseline_executable_compared": a.baseline_cli is not None, "sides": checks}
    jwrite(work / "receipt.json", report)
    print("BLENDER53_SINGLE_LEG_PRODUCTION_DYE_PASS " + json.dumps(report, sort_keys=True, allow_nan=False))


if __name__ == "__main__":
    main()
