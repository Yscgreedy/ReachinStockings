"""Test actual CLI knit-axis packages and render the fixed Cycles A/B control."""

import argparse
from array import array
import hashlib
import json
import math
from pathlib import Path
import shutil
import sys
import tempfile

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_blender53_managed_axis import MANAGED, run_import, template_text
from check_blender53_managed_visual import (
    HEIGHT, WIDTH, luma, metrics, ray_masks,
    read_bundled_body, render, setup_scene, surface,
)


AXIS = "textures/MicroKnitAxis.png"
KNIT_MODE = "managed_baked_micro_knit_axis"
PROFILE_ROWS = {"instep": .10, "calf": .34, "knee": .57, "thigh": .80}


def receipt(package):
    return {p.relative_to(package).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in package.rglob("*") if p.is_file()}


def packaging(uniform, knit):
    before, after = receipt(uniform), receipt(knit)
    assert after.keys() - before.keys() == {AXIS} and not before.keys() - after.keys()
    assert {k for k, v in before.items() if after[k] != v} == {"manifest.json", "import_blender.py"}
    old_manifest = json.loads((uniform/"manifest.json").read_bytes())
    new_manifest = json.loads((knit/"manifest.json").read_bytes())
    descriptor = new_manifest.pop("blender_knit_axis")
    assert new_manifest["files"].count(AXIS) == 1
    new_manifest["files"].remove(AXIS)
    assert new_manifest == old_manifest
    assert descriptor["sha256"] == {k: after[k] for k in (
        "stocking_lod0.glb", "openpbr_material.json", "recipe.rsk.json",
        "textures/MicroDetail_Normal.png", AXIS,
    )}
    assert (uniform/"import_blender.py").read_text(encoding="utf-8") == template_text()
    return after[AXIS]


def principled(material):
    bsdf, = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    return bsdf


def loaded_package(package):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    result = run_import(package)
    stock, = result["imported_meshes"]
    return stock, result["mat"], principled(result["mat"])


def knit_image(mat):
    node, = [n for n in mat.node_tree.nodes if n.label == "Knit axis (Non-Color)"]
    return node


def knit_graph(mat, digest):
    assert mat["reachin_glb_anisotropy_mode"] == KNIT_MODE
    shader = principled(mat)
    tangent, = shader.inputs["Tangent"].links
    weight, = shader.inputs["Anisotropic"].links
    assert tangent.from_node.label == "Knit axis in world"
    assert weight.from_node.label == "Knit anisotropy"
    assert shader.inputs["Anisotropic Rotation"].default_value == 0
    assert not shader.inputs["Anisotropic Rotation"].is_linked
    assert shader.inputs["Alpha"].is_linked and shader.inputs["Normal"].is_linked
    node = knit_image(mat)
    assert node.extension == "REPEAT" and node.interpolation == "Linear"
    assert node.image.colorspace_settings.is_data
    assert node.image.alpha_mode == "CHANNEL_PACKED"
    assert hashlib.sha256(node.image.packed_file.data).hexdigest() == digest
    mapping = node.inputs["Vector"].links[0].from_node
    assert mapping.type == "MAPPING"
    # The line field and original micro-normal image use the *same* mapped
    # socket; no extra KHR rotation, flip or anisotropy offset is applied.
    assert any(n.type == "TEX_IMAGE" and n != node and n.inputs["Vector"].is_linked
               and n.inputs["Vector"].links[0].from_socket == mapping.outputs["Vector"]
               and "MicroDetail_Normal" in n.image.name for n in mat.node_tree.nodes)
    dim = tuple(node.image.size)
    pixels = array("f", [0.0]) * (dim[0] * dim[1] * 4)
    node.image.pixels.foreach_get(pixels)
    unique_moments = len(set(zip(pixels[0::4], pixels[1::4], pixels[2::4])))
    assert unique_moments > 2 and all(pixels[i] == 1.0 for i in range(3, len(pixels), 4))
    return {"png_sha256": digest, "dimension": dim, "distinct_moments": unique_moments,
            "mapping_scale": list(mapping.inputs["Scale"].default_value),
            "pixel_sha256": hashlib.sha256(pixels.tobytes()).hexdigest()}


def socket_state(bsdf):
    related = {"Tangent", "Anisotropic", "Anisotropic Rotation"}
    result = {}
    for socket in bsdf.inputs:
        if socket.name not in related:
            value = socket.default_value
            result[socket.name] = (
                value if isinstance(value, (float, bool)) else tuple(value),
                tuple((link.from_node.type, link.from_node.label, link.from_socket.name)
                      for link in socket.links),
            )
    return result


def width_at_half(profile):
    """An interior, uniquely peaked band with two observed half-max crossings."""
    width = len(profile)
    assert width >= 8
    edge_lo, edge_hi = sum(profile[:2])/2, sum(profile[-2:])/2
    excess = [v - (edge_lo + (edge_hi-edge_lo)*j/(width-1)) for j, v in enumerate(profile)]
    i = max(range(width), key=excess.__getitem__)
    peak = excess[i]
    result = {"peak": peak, "fwhm_fraction": None, "status": "no_unique_resolved_peak"}
    if peak <= 1e-5 or i in (0, width-1) or sum(peak - x <= 1e-6 for x in excess) != 1:
        return result
    half = peak/2
    lo = next((j for j in range(i-1, -1, -1) if excess[j] <= half), None)
    hi = next((j for j in range(i+1, width) if excess[j] <= half), None)
    if lo is None or hi is None or any(x > half for x in (*excess[:lo], *excess[hi+1:])):
        return result
    left = lo + (half-excess[lo])/(excess[lo+1]-excess[lo])
    right = hi - (half-excess[hi])/(excess[hi-1]-excess[hi])
    return {"peak": peak, "fwhm_fraction": (right-left)/width, "status": "resolved"}


def transverse_profiles(mask, stock_report, camera, before, after, bare):
    # Use a fixed height and a single contiguous visible limb run per band.
    # These bands are approximate screen proxies, not registered anatomy.
    low, high = stock_report["bounds_m"][2]
    z0, z1 = (min(v.y for v in camera.data.view_frame(scene=bpy.context.scene)),
              max(v.y for v in camera.data.view_frame(scene=bpy.context.scene)))
    rows = {}
    for pixel in mask:
        row, _ = divmod(pixel, WIDTH)
        rows.setdefault(row, []).append(pixel)
    profiles = {}
    for name, fraction in PROFILE_ROWS.items():
        row = round(HEIGHT*((low + (high-low)*fraction - camera.location.z - z0)/(z1-z0))-.5)
        runs = []
        for pixel in rows.get(row, []):
            if runs and pixel == runs[-1][-1]+1:
                runs[-1].append(pixel)
            else:
                runs.append([pixel])
        eligible = [run for run in runs if len(run) >= 8]
        if not eligible:
            profiles[name] = {"row": row, "status": "no_resolved_visible_run"}
            continue
        run = eligible[0]
        profiles[name] = {
            "row": row, "visible_width_px": len(run),
            "bare_luma": [luma(bare, i) for i in run],
            "uniform": width_at_half([luma(before, i)-luma(bare, i) for i in run]),
            "knit_axis": width_at_half([luma(after, i)-luma(bare, i) for i in run]),
        }
    return profiles


def check_optical_normal(mat, ids, directory, label):
    """Isolate the Alpha input on the reopened, smoothly shaded CLI shell."""
    scene = bpy.context.scene
    scene.cycles.max_bounces = 0
    tree = mat.node_tree
    opacity = principled(mat).inputs["Alpha"].links[0].from_socket
    output, = [n for n in tree.nodes if n.type == "OUTPUT_MATERIAL"]
    scale = output.inputs["Displacement"].links[0].from_node.inputs["Scale"]
    emitter = tree.nodes.new("ShaderNodeEmission")
    tree.links.new(opacity, emitter.inputs["Color"])
    tree.links.new(emitter.outputs[0], output.inputs["Surface"])

    def capture(name):
        pixels = render(scene, directory / f"{label}-opacity-{name}.exr")
        return [pixels[4*i] for i in ids]

    actual = capture("production")
    group = opacity.node.node_tree
    geo, = [n for n in group.nodes if n.type == "NEW_GEOMETRY"]
    dot, = [n for n in group.nodes if n.label == "Normal dot view"]
    group.links.new(geo.outputs["Normal"], dot.inputs[0])
    coupled = capture("coupled")
    scale.default_value = 0
    reference = capture("no-bump")
    errors = [max(abs(a-b) for a, b in zip(values, reference)) for values in (actual, coupled)]
    assert errors[0] < 1e-5 and errors[1] > 1e-4, (label, errors)
    return {"production_max_error": errors[0], "coupled_max_error": errors[1]}


def compare(label, uniform, knit, directory):
    digest = packaging(uniform, knit)
    stock, mat, shader = loaded_package(uniform)
    assert mat["reachin_glb_anisotropy_mode"] == MANAGED
    assert not shader.inputs["Anisotropic"].is_linked
    assert math.isclose(shader.inputs["Anisotropic Rotation"].default_value, .25, abs_tol=1e-6)
    original_path = stock.name
    geometry = surface(stock)[2]
    other_sockets = socket_state(shader)
    read_bundled_body()
    scene, _, _ = setup_scene()
    before = render(scene, directory/f"{label}-uniform.exr")

    stock, mat, shader = loaded_package(knit)
    assert original_path == stock.name and geometry == surface(stock)[2]
    assert other_sockets == socket_state(shader)
    graph = knit_graph(mat, digest)
    body = read_bundled_body()
    scene, cam, _ = setup_scene()
    masks = ray_masks(scene, cam, stock, body)
    after = render(scene, directory/f"{label}-knit.exr")
    stock.hide_render = True
    bare = render(scene, directory/f"{label}-bare.exr")
    stock.hide_render = False
    file = directory/f"{label}-packed.blend"
    # Keep the CLI files unchanged; deliberately give the packed image an
    # unavailable external filename before reopening the blend.
    missing = directory/f"{label}-no-external-axis.png"
    assert not missing.exists()
    knit_image(mat).image.filepath_raw = str(missing)
    bpy.ops.wm.save_as_mainfile(filepath=str(file))
    bpy.ops.wm.open_mainfile(filepath=str(file))
    stock = bpy.data.objects[original_path]
    assert surface(stock)[2] == geometry
    mat, = stock.data.materials
    assert not Path(bpy.path.abspath(knit_image(mat).image.filepath_raw)).exists()
    assert knit_graph(mat, digest) == graph
    repeat = render(bpy.context.scene, directory/f"{label}-knit-reopen.exr")
    roi = metrics(before, after, before, masks["interior_shell"])
    bg = metrics(before, after, before, masks["empty_background"])
    rgb_reopen = max(abs(float(a)-float(b)) for a, b in zip(after, repeat))
    assert roi["abs_delta"]["mean"] > 1e-6
    assert max(bg["rgb_max_abs_delta"]) <= 2e-4
    assert rgb_reopen <= 2e-4
    profiles = transverse_profiles(masks["interior_shell"], geometry, bpy.context.scene.camera,
                                   before, after, bare)
    return {
        "graph": graph, "geometry_sha256": geometry["sha256"], "triangles": geometry["triangles"],
        "pixels": roi["pixels"], "abs_delta": roi["abs_delta"],
        "background_rgb_max_delta": max(bg["rgb_max_abs_delta"]), "packed_reopen_rgb_max_delta": rgb_reopen,
        "transverse_profile_proxies": profiles,
        "optical_normal": check_optical_normal(mat, masks["interior_shell"], directory, label),
    }


def negative_imports(knit, other, directory):
    invalid = directory/"invalid-package"
    shutil.copytree(knit, invalid)
    manifest_name = invalid/"manifest.json"
    original = manifest_name.read_bytes()
    negatives = {
        "missing_descriptor": (manifest_name, lambda: manifest_name.write_bytes(b"{}")),
        "missing_axis": (invalid/AXIS, lambda: (invalid/AXIS).unlink()),
        "stale_axis": (invalid/AXIS, lambda: shutil.copyfile(other/AXIS, invalid/AXIS)),
        "stale_glb": (invalid/"stocking_lod0.glb",
                      lambda: shutil.copyfile(other/"stocking_lod0.glb", invalid/"stocking_lod0.glb")),
        "stale_material": (invalid/"openpbr_material.json",
                           lambda: shutil.copyfile(other/"openpbr_material.json", invalid/"openpbr_material.json")),
        "stale_micro_normal": (invalid/"textures/MicroDetail_Normal.png",
                               lambda: shutil.copyfile(other/"textures/MicroDetail_Normal.png",
                                                       invalid/"textures/MicroDetail_Normal.png")),
        "stale_recipe": (invalid/"recipe.rsk.json",
                        lambda: shutil.copyfile(other/"recipe.rsk.json", invalid/"recipe.rsk.json")),
    }
    for field, key, value in (("version", "version", True), ("grid", "resolution", 64),
                              ("path", "file", "../MicroKnitAxis.png")):
        def mutate(k=key, v=value):
            manifest = json.loads(original)
            manifest["blender_knit_axis"][k] = v
            manifest_name.write_text(json.dumps(manifest), encoding="utf-8")
        negatives[field] = (manifest_name, mutate)

    receipts = []
    for name, (path, mutate) in negatives.items():
        raw = path.read_bytes()
        try:
            bpy.ops.wm.read_factory_settings()
            snapshot = tuple({x.as_pointer() for x in ids} for ids in
                             (bpy.data.objects, bpy.data.materials, bpy.data.images))
            mutate()
            try:
                run_import(invalid)
            except ValueError as err:
                assert "Blender knit-axis package refused" in str(err), (name, err)
                assert snapshot == tuple({x.as_pointer() for x in ids} for ids in
                                         (bpy.data.objects, bpy.data.materials, bpy.data.images))
                receipts.append(name)
            else:
                raise AssertionError("accepted invalid knit-axis package: " + name)
        finally:
            path.write_bytes(raw)
    return receipts


def reject_semantic_mutations(package, control, directory, cases):
    # All file digests otherwise remain valid. Mutate a copy, check the
    # specific reason and verify that the existing scene is unchanged.
    invalid = directory/package.name
    shutil.copytree(package, invalid)
    path = invalid/"manifest.json"
    control_manifest = json.loads((control/"manifest.json").read_bytes())

    def set_manifest(key, value):
        manifest = json.loads(path.read_bytes())
        target = manifest if len(key) == 1 else manifest[key[0]]
        target[key[-1]] = value
        path.write_text(json.dumps(manifest), encoding="utf-8")

    functions = {
        "legal_normal_flip": (("manifest.json",),
            lambda: set_manifest(("normal_convention",), "open_g_l"),
            "normal convention disagrees"),
        "legal_gl_normal_flip": (("manifest.json",),
            lambda: set_manifest(("normal_convention",), "direct_x"),
            "normal convention disagrees"),
        "legal_beta_drift": (("manifest.json",),
            lambda: set_manifest(("optics", "fresnel_beta"), 3.75),
            "Optics V1 descriptor disagrees"),
        "legal_grazing_drift": (("manifest.json",),
            lambda: set_manifest(("optics", "min_abs_ndotv"), .21),
            "Optics V1 descriptor disagrees"),
        "wrong_weave": (("manifest.json",),
            lambda: set_manifest(("weave_type",), "micro_rib"),
            "bake grid/weave disagrees"),
        "wrong_macro_grid": (("manifest.json",),
            lambda: set_manifest(("macro_resolution",), 1024),
            "bake grid/weave disagrees"),
        "unexpected_optics": (("manifest.json",),
            lambda: set_manifest(("optics",), control_manifest["optics"]),
            "optics mode disagrees"),
    }

    def remove_optics():
        manifest = json.loads(path.read_bytes())
        del manifest["optics"]
        path.write_text(json.dumps(manifest), encoding="utf-8")

    functions["missing_optics_descriptor"] = (("manifest.json",), remove_optics, "'optics'")
    optics = "textures/OpticsV1.png"

    def stale_optics():
        assert (invalid/optics).read_bytes()[:29] == (control/optics).read_bytes()[:29]
        assert (invalid/optics).read_bytes() != (control/optics).read_bytes()
        shutil.copyfile(control/optics, invalid/optics)

    functions["same_grid_stale_optics"] = ((optics,), stale_optics, "standalone Optics V1 differs")
    functions["missing_optics_image"] = (
        (optics,), lambda: (invalid/optics).unlink(), "missing or oversized textures/OpticsV1.png")
    micro = "textures/MicroDetail_Normal.png"

    def rehashed_stale_micro():
        assert (invalid/micro).read_bytes()[:29] == (control/micro).read_bytes()[:29]
        assert (invalid/micro).read_bytes() != (control/micro).read_bytes()
        shutil.copyfile(control/micro, invalid/micro)
        manifest = json.loads(path.read_bytes())
        manifest["blender_knit_axis"]["sha256"][micro] = hashlib.sha256((invalid/micro).read_bytes()).hexdigest()
        path.write_text(json.dumps(manifest), encoding="utf-8")

    functions["rehashed_stale_micro"] = (
        ("manifest.json", micro), rehashed_stale_micro, "standalone micro normal differs")
    passed = []
    for name in cases:
        files, mutate, reason = functions[name]
        original = {filename: (invalid/filename).read_bytes() for filename in files}
        try:
            bpy.ops.wm.read_factory_settings()
            snapshot = tuple({x.as_pointer() for x in ids} for ids in
                             (bpy.data.objects, bpy.data.materials, bpy.data.images))
            mutate()
            try:
                run_import(invalid)
            except ValueError as exc:
                assert "Blender knit-axis package refused" in str(exc) and reason in str(exc), (name, exc)
                assert snapshot == tuple({x.as_pointer() for x in ids} for ids in
                                         (bpy.data.objects, bpy.data.materials, bpy.data.images))
                passed.append(name)
            else:
                raise AssertionError("accepted conflicting package metadata: " + name)
        finally:
            for filename, data in original.items():
                (invalid/filename).write_bytes(data)
    return passed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("charcoal-off", "charcoal-on", "mist-off", "mist-on", "zero", "rib", "gl"):
        parser.add_argument("--"+name, type=Path, required=True)
    parser.add_argument("--evidence", type=Path)
    args = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    assert bpy.app.version[:2] == (5, 3)
    with tempfile.TemporaryDirectory(prefix="reachin-managed-knit-") as tmp:
        out = args.evidence or Path(tmp)
        out.mkdir(parents=True, exist_ok=True)
        _, mat, shader = loaded_package(args.zero)
        assert mat.get("reachin_glb_anisotropy_mode") != KNIT_MODE
        assert shader.inputs["Anisotropic"].default_value == 0
        assert not shader.inputs["Anisotropic"].is_linked and not shader.inputs["Tangent"].is_linked
        _, mat, _ = loaded_package(args.rib)
        rib = knit_graph(mat, receipt(args.rib)[AXIS])
        _, mat, _ = loaded_package(args.gl)
        gl = knit_graph(mat, receipt(args.gl)[AXIS])
        assert not any(n.label == "DirectX Y- to OpenGL Y+" for n in mat.node_tree.nodes)
        negatives = negative_imports(args.charcoal_on, args.mist_on, out)
        semantic_dir = out/"semantic-negatives"
        semantic_dir.mkdir()
        negatives += reject_semantic_mutations(args.charcoal_on, args.gl, semantic_dir, (
            "legal_normal_flip", "legal_beta_drift", "legal_grazing_drift",
            "wrong_weave", "wrong_macro_grid", "missing_optics_descriptor",
            "same_grid_stale_optics", "missing_optics_image", "rehashed_stale_micro",
        ))
        negatives += reject_semantic_mutations(args.rib, args.charcoal_on, semantic_dir, ("unexpected_optics",))
        negatives += reject_semantic_mutations(args.gl, args.charcoal_on, semantic_dir, ("legal_gl_normal_flip",))
        records = {label: compare(label, getattr(args, label+"_off"), getattr(args, label+"_on"), out)
                   for label in ("charcoal", "mist")}
        result = {"blender": bpy.app.version_string, "recipes": records, "micro_rib": rib, "open_gl_control": gl,
                  "zero_strength_isotropic": True, "preflight_negatives": negatives,
                  "evidence": "actual CC0 CLI product, fixed Cycles CPU; not a photo match"}
        print("BLENDER53_MANAGED_KNIT_AXIS_PASS " + json.dumps(result, allow_nan=False))


if __name__ == "__main__":
    main()
