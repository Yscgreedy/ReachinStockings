"""Installed native dye editor and packed SVG replay in a fresh Blender process."""
import copy
import json
import os
from pathlib import Path
import runpy
import struct
import sys
import tempfile
from unittest.mock import patch
import zlib

import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
before = list(sys.path)
sys.path.insert(0, str(HERE))
try:
    import test_dye_editor_addon as editor
    from test_session_dyed_attachment import _readback, _same_readback
finally:
    sys.path[:] = before
f = editor.fixture
OUT = f.OUT
SVG = b'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
<path d="M-1 0H63L-1 64Z" transform="translate(1 0)" fill="#000000" fill-opacity="0.75"/>
</svg>'''
# x+y < 64. One of four sub-centres on a diagonal texel is strictly inside.
COVERAGE = bytes(191 if x+y < 63 else 48 if x+y == 63 else 0
                 for y in range(64) for x in range(64))
SVG_NAME = f"svg-mask-v1-{f.sha(SVG)}.svg"
BASE = "BaseColor (sRGB, linear A)"


def gray_png():
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data)))
    rows = b"".join(b"\0" + COVERAGE[i:i+64] for i in range(0, 4096, 64))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 64, 8, 0, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def package(source, binding, label, vector):
    folder = OUT / "retained"
    layers = json.loads(source.read_bytes())
    data = SVG if vector else gray_png()
    digest = f.sha(data)
    key = {"id": "diagonal", "revision": 2}
    layers["assets"].append(dict(key=key, kind="svg_mask" if vector else "png_mask",
                                 encoding="linear_coverage" if vector else "linear_gray",
                                 content_sha256=digest))
    top = copy.deepcopy(layers["layers"][0])
    top.update(id="diagonal", source={"kind": "asset", "key": key},
               dye={"color_linear_rgb": [0.04, 0.8, 0.13], "weight": 1.0})
    layers["layers"].append(top)
    raw = folder / "input"
    raw.write_bytes(data)
    saved = OUT / label
    f.invoke("pattern-layers", "--input", f.write(folder / "authored.json", layers),
             "--svg" if vector else "--png", digest, raw, "--out", saved)
    raw.unlink()
    for image in saved.glob("*-*.png"):
        if not image.name.startswith("png-mask-"):
            image.unlink()
    doc = saved / "layers.json"
    return f.write(saved / "binding.json", dict(binding, dye=dict(
        binding["dye"], document=doc.name, document_sha256=f.sha(doc.read_bytes()))))


def verify_packed(expected):
    obj, = [o for o in bpy.context.scene.objects if "reachin_native_dyed_attachment" in o]
    receipt = json.loads(obj["reachin_native_dyed_attachment"])["dye_layers"]
    assert receipt == expected
    assert not receipt["source_resources_embedded"] and not receipt["source_document_embedded"]
    assert receipt["mask_sampler"] == "png-mask-v1+rgb-luminance-v1+svg-mask-v1"
    assert receipt["resources"][1] == dict(file=SVG_NAME, sha256=f.sha(SVG),
        rasterizer="svg-mask-v1", encoding="linear_coverage", coverage_grid=[64, 64],
        coverage_u8_sha256=f.sha(COVERAGE))
    mat, = obj.data.materials
    bsdf, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    node = bsdf.inputs["Base Color"].links[0].from_node
    assert node.label == BASE and node.image.colorspace_settings.name == "sRGB"
    assert node.inputs["Vector"].links[0].from_node.uv_map == "UVMap"
    assert all(n.image.packed_file for n in mat.node_tree.nodes if n.type == "TEX_IMAGE" and n.image)
    assert f.sha(f.image_data(obj, BASE)) == receipt["base_color_rgba8_sha256"]
    assert any(mod.type == "ARMATURE" and mod.object for mod in obj.modifiers)


def negative(binding, pair, lib, abi):
    src = binding.parent / SVG_NAME
    snapshot = editor.package(binding.parent)
    src.write_bytes(SVG+b" ")
    f.reject(binding, "LEFT", False, "SVG SHA-256 mismatch", pair, lib)
    bpy.context.scene.reachin_dye.output = str(OUT / "rejected")
    editor.reject(bpy.ops.reachin.save_dye, "Changed or oversized")
    assert not (OUT / "rejected").exists()
    src.unlink()
    f.reject(binding, "LEFT", False, "SVG unavailable", pair, lib)
    src.write_bytes(SVG)
    bad = OUT / "invalid"
    bad.mkdir()
    for png in binding.parent.glob("png-mask-*.png"):
        (bad / png.name).write_bytes(png.read_bytes())
    for xml, reason in [(SVG.replace(b"</svg>", b"<script/></svg>"), "unsupported SVG content"),
                        (SVG.replace(b"#000000", b"url(file:///x)"), "solid SVG fill")]:
        digest = f.sha(xml)
        (bad / f"svg-mask-v1-{digest}.svg").write_bytes(xml)
        doc = json.loads((binding.parent / "layers.json").read_bytes())
        doc["assets"][1]["content_sha256"] = digest
        layers = f.write(bad / "layers.json", doc)
        broken = json.loads(binding.read_bytes())
        broken["dye"]["document_sha256"] = f.sha(layers.read_bytes())
        f.reject(f.write(bad / "binding.json", broken), "LEFT", False, reason, pair, lib)
    actual = abi.StaticAssetsView.native_attachment_receipt

    def stale(self):
        receipt = actual(self)
        receipt["dyed"]["dye_layers"]["resources"][1]["sha256"] = "0"*64
        return receipt

    with patch.object(abi.StaticAssetsView, "native_attachment_receipt", stale):
        f.reject(binding, "LEFT", False, "Invalid retained mask SHA-256", pair, lib)
    assert snapshot == editor.package(binding.parent)


def placed_binding(path, placement):
    doc = json.loads(path.read_bytes())
    doc.update(schema="reachin-blender-local-dyed-bind.v1", placement=placement)
    return f.write(path.with_name("placed.json"), doc)


def placed_readback(names, placement):
    body, arm = bpy.data.objects["Surface"], bpy.data.objects["Control"]
    obj, = [o for o in bpy.context.scene.objects if "reachin_native_attachment" in o]
    assert obj.parent == body and obj["reachin_attachment_side"] == "left"
    assert json.loads(obj["reachin_local_bind"]) == dict(
        schema="reachin-blender-local-dyed-bind.v1", placement=placement)
    result = _readback(obj, body, arm, names)
    assert len(result["signature"][0]) == 594 and len(result["signature"][2]) == 3117
    assert len(result["packed"]) >= 4
    world = Matrix([placement["body_world"][i:i+4] for i in range(0, 16, 4)])
    for co, point in zip(result["signature"][0], result["pose"][0], strict=True):
        assert (world @ Vector(co) - Vector(point)).length <= 1e-5
    return obj, result


def placed(pair, names, legacy, reference, revision, old, expected, receipt, materials, lib):
    body, arm = pair[:2]
    move = Matrix.Translation((1.25, -2.5, 0.375)) @ Matrix.Rotation(0.69, 4, "Z")
    for obj in (body, arm):
        obj.matrix_world = move @ obj.matrix_world
    bpy.context.view_layer.update()
    placement = {key: [x for row in obj.matrix_world for x in row]
                 for key, obj in (("body_world", body), ("arm_world", arm))}
    original = f.source_snapshot(body, arm)
    control = placed_binding(legacy, placement)
    png = placed_binding(reference, placement)
    vector = placed_binding(revision, placement)
    src = vector.parent / SVG_NAME
    snapshot = editor.package(vector.parent)
    try:
        src.write_bytes(SVG + b" ")
        f.reject(vector, "LEFT", False, "SVG SHA-256 mismatch", pair, lib)
        src.unlink()
        f.reject(vector, "LEFT", False, "SVG unavailable", pair, lib)
    finally:
        src.write_bytes(SVG)
    assert snapshot == editor.package(vector.parent)
    stale = copy.deepcopy(placement)
    stale["arm_world"][3] += 0.01
    broken = f.write(vector.with_name("stale.json"), dict(json.loads(vector.read_bytes()), placement=stale))
    f.reject(broken, "LEFT", False, "stale arm_world", pair, lib)

    for path in (control, png, vector):
        assert f.bind(path) == {"FINISHED"}
        assert f.source_snapshot(body, arm) == original and lib.reachin_live_handle_count() == 0
        obj, result = placed_readback(names, placement)
        assert f.image_data(obj, BASE) == (old if path == control else expected)
        if path == control:
            baseline = result
        else:
            for key in ("native", "signature", "pose"):
                assert result[key] == baseline[key], key
            assert result["dyed"]["recipe"] == baseline["dyed"]["recipe"]
            assert result["packed"].keys() == baseline["packed"].keys()
            for label, texture in baseline["packed"].items():
                if not label.endswith("/" + BASE):
                    assert result["packed"][label] == texture
            if path == png:
                oracle = result
        if path != vector:
            f.tidy(obj, materials)
    # Only the retained document and mask provenance may differ from the PNG oracle.
    png_layers = oracle["dyed"]["dye_layers"]
    assert png_layers["document_sha256"] != receipt["document_sha256"]
    digest = f.sha(gray_png())
    diagonal = dict(file=f"png-mask-v1-{digest}.png", sha256=digest)
    assert sorted(png_layers["resources"], key=lambda r: r["file"]) == sorted(
        [receipt["resources"][0], diagonal], key=lambda r: r["file"])
    assert result["dyed"]["dye_layers"] == receipt
    _same_readback(result, dict(oracle, dyed=dict(oracle["dyed"], dye_layers=receipt)))
    verify_packed(receipt)
    assert bpy.ops.wm.save_as_mainfile(filepath=str(OUT / "placed-svg.blend")) == {"FINISHED"}
    f.write(OUT / "placed.json", dict(names=names, placement=placement, oracle=oracle, receipt=receipt))
    print("PLACED_SVG_PASS", result["base"], flush=True)


def placed_cold():
    assert "reachin_stockings" not in sys.modules
    assert not any(p.is_dir() for p in OUT.iterdir())
    assert bpy.ops.wm.open_mainfile(filepath=str(OUT / "placed-svg.blend")) == {"FINISHED"}
    state = json.loads((OUT / "placed.json").read_bytes())
    _, result = placed_readback(state["names"], state["placement"])
    oracle = state["oracle"]
    _same_readback(result, dict(oracle, dyed=dict(oracle["dyed"], dye_layers=state["receipt"])))
    verify_packed(state["receipt"])
    print("PLACED_SVG_COLD_PASS", result["base"], flush=True)


def main():
    OUT.mkdir()
    pair, names = f.reference()
    body, arm, semantic, rig = pair
    os.environ.pop("REACHIN_FFI_LIB", None)
    archive = runpy.run_path(str(HERE / "build_zip.py"))["build_zip"](OUT / "addon.zip", f.LIB)
    assert bpy.ops.preferences.addon_install(filepath=str(archive), overwrite=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, materials, native_attachment as native
    lib, loaded, _ = abi.load_library()
    assert loaded.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
    assert f.sha(loaded.read_bytes()) == f.sha(f.LIB.read_bytes())
    legacy, _, binding, source, _, original = f.fixture(body, semantic, rig)
    vector = package(source, binding, "vector", True)
    oracle = package(source, binding, "oracle", False)
    body.select_set(True)
    arm.select_set(True)
    bpy.context.view_layer.objects.active = body
    f.configure_render(body)
    draft = editor.opened(vector)
    negative(vector, pair, lib, abi)
    draft.rows[1].mirror_u = True
    revision = editor.save(OUT / "edited")
    assert (revision.parent / SVG_NAME).read_bytes() == SVG
    assert editor.opened(revision).rows[1].mirror_u
    draft = editor.opened(oracle)
    draft.rows[1].mirror_u = True
    reference = editor.save(OUT / "png-edited")
    cli = OUT / "cli-svg"
    f.invoke("single-leg", "--wardrobe", OUT / "source/wardrobe.json", "--overrides",
             OUT / "source/overrides.json", "--dye-layers", revision.parent / "layers.json",
             "--dye-filter", "area", "--out", cli)
    assert (cli / SVG_NAME).read_bytes() == SVG
    manifest = json.loads((cli / "single_leg_manifest.json").read_bytes())["dye_layers"]
    assert manifest["document_sha256"] == f.sha((revision.parent / "layers.json").read_bytes())
    expected = f.rgba_png(f.glb(cli)[0])
    old = f.rgba_png(f.glb(original)[0])
    assert expected != old and expected[3::4] == old[3::4]
    frames = {}
    for name, path in [("original", legacy), ("png", reference), ("svg", revision)]:
        if name == "svg":
            editor.opened(path)
            bpy.context.scene.reachin_stockings.micro_knit_axis = False
            assert bpy.ops.reachin.attach_saved_dye() == {"FINISHED"}
        else:
            assert f.bind(path) == {"FINISHED"}
        obj, = [o for o in bpy.context.scene.objects if native.ATTACHMENT_PROP in o]
        assert f.image_data(obj, BASE) == (old if name == "original" else expected)
        frames[name] = f.render(name)
        if name != "svg":
            f.tidy(obj, materials)
    receipt = json.loads(obj["reachin_native_dyed_attachment"])["dye_layers"]
    for field in ("resources", "document_sha256", "mask_sampler", "base_color_png_sha256", "dye_filter"):
        assert receipt[field] == manifest[field]
    verify_packed(receipt)
    delta = f.difference(frames["original"], frames["svg"])
    assert delta["changed_pixels"] >= 20 and delta["max_linear_rgb"] > .003, delta
    parity = f.maxdelta(frames["png"], frames["svg"])
    assert parity <= 1e-6 and lib.reachin_live_handle_count() == 0
    assert bpy.ops.wm.save_as_mainfile(filepath=str(OUT / "svg.blend")) == {"FINISHED"}
    f.write(OUT / "report.json", dict(receipt=receipt, delta=delta, png_max_delta=parity,
                                     lib_sha256=f.sha(loaded.read_bytes())))
    f.tidy(obj, materials)
    placed(pair, names, legacy, reference, revision, old, expected, receipt, materials, lib)
    evidence = Path(tempfile.mkdtemp(prefix="svg-input-evidence-", dir=OUT.parent))
    print("SVG_INPUT_ARCHIVE", evidence, flush=True)
    for folder in list(OUT.iterdir()):
        if folder.is_dir():
            folder.rename(evidence / folder.name)
    print("SVG_DYE_PASS", delta, parity, flush=True)


def cold():
    assert "reachin_stockings" not in bpy.context.preferences.addons
    assert not (OUT / "edited").exists()
    assert bpy.ops.wm.open_mainfile(filepath=str(OUT / "svg.blend")) == {"FINISHED"}
    report = json.loads((OUT / "report.json").read_bytes())
    verify_packed(report["receipt"])
    saved = bpy.data.images.load(str(OUT / "svg.exr"), check_existing=False)
    expected = tuple(saved.pixels)
    bpy.data.images.remove(saved)
    delta = f.maxdelta(expected, f.render("cold"))
    assert delta <= 1e-6, delta
    print("SVG_DYE_COLD_PASS", delta, flush=True)
    placed_cold()


if __name__ == "__main__":
    if not __debug__ or not bpy.app.background or bpy.data.filepath:
        raise RuntimeError("requires a fresh background process with assertions")
    assert bpy.app.version == (5, 3, 0) and bpy.app.build_hash == b"02f0899d78e3"
    cold() if os.getenv("REACHIN_SVG_COLD") == "1" else main()
