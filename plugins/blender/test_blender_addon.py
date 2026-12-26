"""Background Blender regression test for the ReachinStockings native addon (#65).

Run with an isolated BLENDER_USER_RESOURCES directory:
  TMP=$(mktemp -d)
  BLENDER_USER_RESOURCES="$TMP" blender --background --factory-startup --python-exit-code 1 \
    --python plugins/blender/test_blender_addon.py -- \
    --lib target/release/libreachin_ffi.dylib \
    --write-report target/blender-addon-v1-report.json
  rm -rf "$TMP"
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import runpy
import struct
import sys
import tempfile
import zlib
from array import array
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

REPO_ROOT = Path(__file__).resolve().parents[2]
FIXTURE_RECIPE = REPO_ROOT / "validation" / "asset-v1" / "black.rsk.json"
EXPECTED_JSON = REPO_ROOT / "validation" / "asset-v1" / "expected.json"
BUNDLED_OBJ = REPO_ROOT / "crates" / "reachin-body" / "assets" / "mannequins" / "cc0_female_lower.obj"

CORNERS = (
    ("ankle", "negative_x", 2071),
    ("ankle", "positive_x", 6812),
    ("calf", "negative_x", 1660),
    ("calf", "positive_x", 6203),
    ("knee", "negative_x", 1335),
    ("knee", "positive_x", 5874),
    ("thigh", "negative_x", 424),
    ("thigh", "positive_x", 4967),
    ("welt", "negative_x", 180),
    ("welt", "positive_x", 4719),
)


def assert_close(actual: float, expected: float, tol: float, label: str) -> None:
    if not math.isfinite(actual) or not math.isfinite(expected) or abs(actual - expected) > tol:
        raise AssertionError(f"{label}: got {actual}, expected {expected} (tol {tol})")


def matrix_from_rows(rows: list[list[float]]) -> Matrix:
    return Matrix(rows)


def load_obj_z_up(path: Path, name: str) -> bpy.types.Object:
    verts = []
    faces = []
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "v":
            x, y, z = map(float, parts[1:4])
            # Y-up meters -> Blender Z-up meters (matches tools/test_blender_import_fit.py)
            verts.append((x, -z, y))
        elif parts[0] == "f":
            faces.append(tuple(int(p.split("/")[0]) - 1 for p in parts[1:]))
    mesh = bpy.data.meshes.new(f"{name}_Mesh")
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj



def engine_capability_snapshot(obj):
    material, = [m for m in obj.data.materials if m and m.get("reachin_managed")]
    receipt = json.loads(material["reachin_optics_capabilities"])["engine_capabilities"]
    bsdf, = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    assert receipt["schema"] == 1 and receipt["build_hash"] == "02f0899d78e3"
    assert receipt["assessment"] == "source_conditioned_not_render_measurement"
    inputs = receipt["inputs"]
    for name in ("Alpha", "Tangent", "Roughness", "Anisotropic", "Diffuse Roughness", "Thin Wall", "Transmission Weight"):
        assert inputs[name]["mapped"]["mode"] == ("linked" if bsdf.inputs[name].is_linked else "constant")
    for name in ("Diffuse Roughness", "Anisotropic", "Anisotropic Rotation", "Tangent"):
        assert inputs[name]["effective"]["BLENDER_EEVEE"]["state"] == "ignored_by_engine"
    assert inputs["Transmission Weight"]["mapped"]["stored_default"] == 0.0
    assert inputs["Thin Wall"]["effective"]["CYCLES"]["state"] == "inactive_for_current_graph"
    return receipt

def read_mesh_in_canonical(obj: bpy.types.Object) -> tuple[list[tuple[float, float, float]], list[tuple[float, float, float]], list[tuple[float, float]], list[int]]:
    meta = json.loads(obj["reachin_stockings_meta"])
    canon_from_local = matrix_from_rows(meta["canonical_from_local"])
    rot3 = canon_from_local.to_3x3()
    normal_mat = rot3.inverted_safe().transposed()
    mesh: bpy.types.Mesh = obj.data
    positions = [tuple(canon_from_local @ v.co) for v in mesh.vertices]
    normals_sum = [Vector((0.0, 0.0, 0.0)) for _ in mesh.vertices]
    normals_seen = [0 for _ in mesh.vertices]
    uvs = [(0.0, 0.0) for _ in mesh.vertices]
    uv_data = mesh.uv_layers["UVMap"].data
    indices: list[int] = []
    for poly in mesh.polygons:
        assert len(poly.vertices) == 3, "Expected triangle mesh"
        for li in poly.loop_indices:
            vi = mesh.loops[li].vertex_index
            indices.append(int(vi))
            uvs[vi] = (float(uv_data[li].uv[0]), float(uv_data[li].uv[1]))
            cn = normal_mat @ mesh.corner_normals[li].vector
            normals_sum[vi] += cn
            normals_seen[vi] += 1
    normals = []
    for i, acc in enumerate(normals_sum):
        if normals_seen[i] > 0 and acc.length > 1e-8:
            acc.normalize()
        normals.append((float(acc.x), float(acc.y), float(acc.z)))
    return positions, normals, uvs, indices


def check_knit_axis_opt_in(settings, abi, loaded_lib, frozen_recipe):
    """Exercise the actual installed add-on and Rust texture, including its old-ABI fallback."""
    def active_material():
        return settings.generated_bundled_object.active_material

    def images(material):
        result = {}

        def visit(tree):
            for node in tree.nodes:
                if node.type == "TEX_IMAGE" and not node.label.startswith("Knit axis ("):
                    assert node.image is not None and node.image.packed_file is not None
                    pixels = array("f", [0.0]) * len(node.image.pixels)
                    node.image.pixels.foreach_get(pixels)
                    result[node.label] = hashlib.sha256(pixels.tobytes()).hexdigest()
                elif node.type == "GROUP" and node.node_tree is not None:
                    visit(node.node_tree)

        visit(material.node_tree)
        assert result
        return result

    def mode():
        return json.loads(active_material()["reachin_optics_capabilities"])["tangent_mode"]

    real_texture = abi.StaticAssetsHandle.texture_u8
    calls = []

    def monitored(handle, kind):
        if kind == abi.REACHIN_TEXTURE_MICRO_KNIT_AXIS:
            calls.append(kind)
        return real_texture(handle, kind)

    assert settings.rebuild_material and not settings.micro_knit_axis
    try:
        abi.StaticAssetsHandle.texture_u8 = monitored
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert not calls and mode() == "uv_tangent_anisotropic"
        stock = settings.generated_bundled_object
        frozen_mesh = read_mesh_in_canonical(stock)
        frozen_images = images(active_material())

        settings.micro_knit_axis = True
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert calls == [abi.REACHIN_TEXTURE_MICRO_KNIT_AXIS]
        assert mode() == "micro_knit_axis"
        assert settings.generated_bundled_object == stock
        assert read_mesh_in_canonical(stock) == frozen_mesh
        assert images(active_material()) == frozen_images
        knit, = [n for n in active_material().node_tree.nodes if n.label.startswith("Knit axis (")]
        assert knit.image.packed_file is not None and knit.image.colorspace_settings.name == "Non-Color"
        assert tuple(knit.image.size) == (frozen_recipe["export"]["micro_resolution"],) * 2

        keep = active_material()
        settings.rebuild_material = False
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert active_material() == keep and len(calls) == 1
        settings.rebuild_material = True

        def legacy_texture(handle, kind):
            if kind == abi.REACHIN_TEXTURE_MICRO_KNIT_AXIS:
                raise abi.ReachinAbiError("out_of_range", "older ABI 1.0 texture kind", abi.REACHIN_STATUS_OUT_OF_RANGE)
            return real_texture(handle, kind)

        abi.StaticAssetsHandle.texture_u8 = legacy_texture
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert mode() == "uv_tangent_anisotropic" and images(active_material()) == frozen_images

        fishnet = {**frozen_recipe, "textile": {**frozen_recipe["textile"], "weave_type": "fishnet"}}
        with abi.generate_static_assets(loaded_lib, json.dumps(fishnet)) as handle:
            assert real_texture(handle, abi.REACHIN_TEXTURE_MICRO_KNIT_AXIS) is None
    finally:
        abi.StaticAssetsHandle.texture_u8 = real_texture
        settings.rebuild_material = True
        settings.micro_knit_axis = False
    print("BLENDER_KNIT_AXIS_ABI_PASS opt-in/off, no non-target changes, preserve material, old ABI and fishnet")



def check_render_budget_opt_in(settings, abi, recipe, frozen_recipe, loaded_lib, tmp):
    """Installed native LOD0 budgets, actual receipts, rollback, undo and old-core guard."""
    from reachin_stockings import render_budget

    assert abi.supports_render_budget(loaded_lib)
    design = json.loads(json.dumps(frozen_recipe))
    design["export"].update(macro_resolution=256, micro_resolution=64)
    fixture = tmp / "render-budget.rsk.json"
    fixture.write_text(json.dumps(design), encoding="utf-8")
    assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(fixture))
    assert settings.render_triangle_budget_mode == "legacy"
    settings.rebuild_material = False

    def generate():
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert loaded_lib.reachin_live_handle_count() == 0
        return bpy.context.scene.reachin_stockings.generated_bundled_object

    def readback(mode, expected, target=None, shortfall=None):
        stock = bpy.context.scene.reachin_stockings.generated_bundled_object
        meta = json.loads(stock["reachin_stockings_meta"])
        assert len(stock.data.polygons) == expected == meta["triangle_count"]
        assert len(stock.data.loops) == expected * 3
        assert all(p.loop_total == 3 for p in stock.data.polygons)
        assert stock.active_material.name == old_material_name
        saved = json.loads(stock.reachin_stockings.recipe_json)
        assert f"{expected:,}" in bpy.context.scene.reachin_stockings.last_render_budget_summary
        if mode == "legacy":
            assert "render_triangle_budget" not in meta
            assert "render_triangle_budget" not in saved["export"]
        else:
            receipt = meta["render_triangle_budget"]
            assert meta["render_triangle_budget_request"] == saved["export"]["render_triangle_budget"]
            assert meta["render_triangle_budget_request"]["mode"] == mode
            assert receipt["original_triangles"] == baseline
            assert receipt["actual_triangles"] == expected
            assert receipt["target_triangles"] == (expected if target is None else target)
            assert receipt["shortfall"] == shortfall
            if expected > baseline:
                assert meta["has_tangents"] and meta["topology_matches"]
                assert stock.data.attributes.get("reachin_tangent") is not None
                assert stock.data.attributes.get("reachin_tangent_sign") is not None
        return stock

    def unchanged_state():
        s = bpy.context.scene.reachin_stockings
        stock = s.generated_bundled_object
        return (
            stock.as_pointer(), stock.data.as_pointer(), stock["reachin_stockings_meta"],
            stock.reachin_stockings.recipe_json, stock.active_material.as_pointer(),
            s.last_render_budget_summary,
            {o.as_pointer() for o in bpy.data.objects},
            {m.as_pointer() for m in bpy.data.meshes},
            {m.as_pointer() for m in bpy.data.materials},
        )

    def reject(message):
        snapshot = unchanged_state()
        try:
            bpy.ops.reachin.generate_stocking()
            raise AssertionError(f"Expected density request rejection: {message}")
        except RuntimeError as exc:
            assert message in str(exc), str(exc)
        assert unchanged_state() == snapshot
        assert loaded_lib.reachin_live_handle_count() == 0

    stock = generate()
    old_material_name = stock.active_material.name
    baseline = json.loads(EXPECTED_JSON.read_text(encoding="utf-8"))["triangles"]
    stock_name = stock.name
    readback("legacy", baseline)
    capped = {
        "original_triangles": baseline, "target_triangles": render_budget.MAX_TRIANGLES,
        "actual_triangles": baseline * 16, "subdivision_levels": 2,
        "shortfall": "experimental_level_limit",
    }
    assert render_budget.verify_receipt(
        {"mode": "custom", "triangles": render_budget.MAX_TRIANGLES},
        capped, baseline * 16, True,
    ) == capped

    # Exact recipe load and UI synchronization, including explicit null reset.
    for malformed in [
        {"mode": "4x", "triangles": 123}, {"mode": "custom", "triangles": True},
        {"mode": "custom", "triangles": render_budget.MAX_TRIANGLES + 1},
    ]:
        invalid = json.loads(json.dumps(design))
        invalid["export"]["render_triangle_budget"] = malformed
        try:
            recipe.parse_recipe_json(json.dumps(invalid))
            raise AssertionError(f"Invalid density request: {malformed}")
        except ValueError:
            pass
    explicit = json.loads(json.dumps(design))
    explicit["export"]["render_triangle_budget"] = {"mode": "original"}
    fixture.write_text(json.dumps(explicit), encoding="utf-8")
    assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(fixture))
    assert settings.render_triangle_budget_mode == "original"
    assert generate().name == stock_name
    readback("original", baseline)

    settings.render_triangle_budget_mode = "4x"
    assert generate().name == stock_name
    readback("4x", baseline * 4)
    bpy.ops.ed.undo_push(message="Before render density 16x")
    settings.render_triangle_budget_mode = "16x"
    assert generate().name == stock_name
    readback("16x", baseline * 16)
    bpy.ops.ed.undo_push(message="After render density 16x")
    assert "FINISHED" in bpy.ops.ed.undo()
    settings = bpy.context.scene.reachin_stockings
    readback("4x", baseline * 4)

    settings.render_triangle_target = baseline * 5
    settings.render_triangle_budget_mode = "custom"
    assert generate().name == stock_name
    readback("custom", baseline * 4, baseline * 5, "between_uniform_steps")
    assert "between uniform steps" in settings.last_render_budget_summary

    settings.render_triangle_target = 1
    reject("render_triangle_budget")
    settings.render_triangle_budget_mode = "original"

    # A core advertising the symbol but returning absent or contradictory data
    # must not publish any scene changes. Context-managed ABI ownership must
    # release the generated handle even when receipt validation fails.
    real_receipt = abi.StaticAssetsHandle.render_budget_receipt
    try:
        abi.StaticAssetsHandle.render_budget_receipt = lambda _handle: None
        reject("did not return a render triangle budget receipt")

        def broken_receipt(handle):
            receipt = real_receipt(handle)
            assert receipt is not None
            return {**receipt, "actual_triangles": receipt["actual_triangles"] + 1}

        abi.StaticAssetsHandle.render_budget_receipt = broken_receipt
        reject("does not match delivered LOD0")
    finally:
        abi.StaticAssetsHandle.render_budget_receipt = real_receipt

    # Simulate an older ABI 1.x library without the optional symbol. Explicit
    # requests stop before calling generation; an explicit user switch back
    # to Legacy / Off still runs the original path and shows the actual count.
    real_support = abi.supports_render_budget
    real_generate = abi.generate_static_assets
    calls = []

    def monitored_generate(*args, **kwargs):
        calls.append(True)
        return real_generate(*args, **kwargs)

    try:
        abi.supports_render_budget = lambda _lib: False
        abi.generate_static_assets = monitored_generate
        settings.render_triangle_budget_mode = "4x"
        reject("select Legacy / Off")
        assert not calls
        settings.render_triangle_budget_mode = "legacy"
        assert generate().name == stock_name and len(calls) == 1
        readback("legacy", baseline)
        assert "unsupported by core" in settings.last_render_budget_summary
    finally:
        abi.supports_render_budget = real_support
        abi.generate_static_assets = real_generate

    # Restore the frozen recipe for the remaining selected-body lifecycle tests.
    explicit["export"]["render_triangle_budget"] = None
    fixture.write_text(json.dumps(explicit), encoding="utf-8")
    assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(fixture))
    assert settings.render_triangle_budget_mode == "legacy"
    assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(FIXTURE_RECIPE))
    generate()
    readback("legacy", baseline)
    settings.rebuild_material = True
    print(
        f"BLENDER_RENDER_BUDGET_PASS original={baseline} 4x={baseline * 4} "
        f"16x={baseline * 16} custom_target={baseline * 5} "
        "old-core/missing/mismatch/invalid rollback, material preserved, undo, legacy restored"
    )
    return settings


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--write-report", type=Path, default=None)
    args = parser.parse_args(argv)

    lib_path = args.lib.resolve()
    assert lib_path.is_file(), f"Missing shared library: {lib_path}"

    # Unset inherited overrides: this must use the actual library inside the installed ZIP.
    os.environ.pop("REACHIN_FFI_LIB", None)

    # 1. Package & install cleanly in isolated BLENDER_USER_RESOURCES
    builder = runpy.run_path(str(Path(__file__).resolve().parent / "build_zip.py"))
    with tempfile.TemporaryDirectory() as tmpdir:
        tmp = Path(tmpdir)
        zip_path = builder["build_zip"](tmp / "reachin_stockings.zip", lib_path)
        assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(zip_path), overwrite=True)
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        assert "FINISHED" in bpy.ops.preferences.addon_disable(module="reachin_stockings")
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")

        import reachin_stockings
        from reachin_stockings import abi, geometry, materials, recipe
        assert reachin_stockings.bl_info["blender"] == (5, 3, 0)
        assert bpy.app.version >= (5, 3, 0)

        # 2. Missing library & ABI mismatch error handling
        prefs = bpy.context.preferences.addons["reachin_stockings"].preferences
        assert not prefs.library_path
        addon_dir = Path(abi.__file__).resolve().parent
        plat, lib_name = abi.platform_lib_subpath()
        packaged = addon_dir / "lib" / plat / lib_name
        assert addon_dir != Path(__file__).resolve().parent / "reachin_stockings"
        assert packaged.is_file()
        assert hashlib.sha256(packaged.read_bytes()).digest() == hashlib.sha256(lib_path.read_bytes()).digest()
        prefs.library_path = str(tmp / "does_not_exist.dylib")
        try:
            abi.load_library(prefs.library_path)
            raise AssertionError("Expected missing_library error")
        except abi.ReachinAbiError as exc:
            assert exc.kind == "missing_library", exc.kind

        prefs.library_path = ""
        assert abi.discover_library().resolve() == packaged
        loaded_lib, used_path, lib_info = abi.load_library()
        assert used_path.resolve() == packaged
        os.environ["REACHIN_FFI_LIB"] = str(tmp / "missing-env-library")
        try:
            abi.load_library()
            raise AssertionError("Missing explicit environment library must not fall back")
        except abi.ReachinAbiError as exc:
            assert exc.kind == "missing_library"
        finally:
            os.environ.pop("REACHIN_FFI_LIB", None)
        assert lib_info["abi_version"] == "1.0.0"
        try:
            abi.check_abi_compatibility(99, 0, loaded_lib)
            raise AssertionError("Expected incompatible_version error")
        except abi.ReachinAbiError as exc:
            assert exc.kind == "incompatible_version", exc.kind

        assert "FINISHED" in bpy.ops.reachin.check_core_library()

        # 3. Bundled #60 fixture generation & canonical readback verification
        bpy.ops.wm.read_factory_settings(use_empty=True)
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""
        settings = bpy.context.scene.reachin_stockings
        assert abi.discover_library().resolve() == packaged
        settings.body_mode = "BUNDLED_MANNEQUIN"
        frozen_recipe = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
        assert recipe.DEFAULT_RECIPE == frozen_recipe
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert json.loads(settings.generated_bundled_object.reachin_stockings.recipe_json) == frozen_recipe
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(FIXTURE_RECIPE))
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()

        bundled_obj = settings.generated_bundled_object
        assert bundled_obj is not None and bundled_obj.type == "MESH"
        expected = json.loads(EXPECTED_JSON.read_text(encoding="utf-8"))
        positions, normals, uvs, indices = read_mesh_in_canonical(bundled_obj)
        assert len(positions) == expected["vertex_count"]
        assert len(indices) // 3 == expected["triangles"]
        idx_crc = f"{zlib.crc32(b''.join(struct.pack('<I', i) for i in indices)) & 0xFFFFFFFF:08x}"
        assert idx_crc == expected["index_crc32"], f"{idx_crc} != {expected['index_crc32']}"

        meta = json.loads(bundled_obj["reachin_stockings_meta"])
        assert meta["piece_triangles"] == expected["piece_triangles"]

        with abi.generate_static_assets(loaded_lib, FIXTURE_RECIPE.read_text(encoding="utf-8")) as handle:
            mat = handle.material()
            engine_receipt = engine_capability_snapshot(bundled_obj)
            for socket, field in (("Diffuse Roughness", "base_diffuse_roughness"), ("Anisotropic", "specular_roughness_anisotropy"), ("Thin Wall", "geometry_thin_walled")):
                assert engine_receipt["inputs"][socket]["requested"]["value"] == mat[field]
            base_tex = handle.texture_u8(abi.REACHIN_TEXTURE_BASE_COLOR)
            opt_tex = handle.texture_u8(abi.REACHIN_TEXTURE_OPTICS_V1)
            assert base_tex is not None and opt_tex is not None

            samples_out = []
            for spec, es in zip(CORNERS, expected["samples"]):
                region, side, corner = spec
                vi = indices[corner]
                pos = list(positions[vi])
                nrm = list(normals[vi])
                uv_gltf = [uvs[vi][0], 1.0 - uvs[vi][1]]
                for k in range(3):
                    assert_close(pos[k], es["position_m"][k], 1e-5, f"{region}.{side}.pos[{k}]")
                    assert_close(nrm[k], es["normal"][k], 1e-4, f"{region}.{side}.nrm[{k}]")
                for k in range(2):
                    assert_close(uv_gltf[k], es["uv"][k], 1e-6, f"{region}.{side}.uv[{k}]")
                px = min(int(math.floor((uv_gltf[0] % 1.0) * base_tex["width"])), base_tex["width"] - 1)
                py = max(0, min(int(math.floor(uv_gltf[1] * base_tex["height"])), base_tex["height"] - 1))
                assert [px, py] == es["pixel"]
                p_idx = px + py * base_tex["width"]
                mesh = bundled_obj.data
                ta = mesh.attributes["reachin_tangent"].data[vi].vector
                ts = mesh.attributes["reachin_tangent_sign"].data[vi].value
                tc = (matrix_from_rows(meta["canonical_from_local"]).to_3x3() @ ta).normalized()
                samples_out.append(
                    {
                        "region": region,
                        "side": side,
                        "corner": corner,
                        "position_m": pos,
                        "normal": nrm,
                        "tangent": [*tc, ts],
                        "uv": uv_gltf,
                        "pixel": [px, py],
                        "optics_rgb8": [int(opt_tex["bytes"][3 * p_idx + c]) for c in range(3)],
                        "alpha8": int(base_tex["bytes"][4 * p_idx + 3]),
                    }
                )

            if args.write_report is not None:
                args.write_report.parent.mkdir(parents=True, exist_ok=True)
                report = {
                    "version": 1,
                    "fixture": "sheer_20d_black",
                    "mannequin": "cc0_female_standard",
                    "body_source": "builtin_cc0_female_lower",
                    "fit": "preview_shape",
                    "space": "RH_Y_UP_m",
                    "pose": "bind",
                    "lod": 0,
                    "resolution": int(base_tex["width"]),
                    "vertex_count": len(positions),
                    "triangles": len(indices) // 3,
                    "index_crc32": idx_crc,
                    "piece_triangles": meta["piece_triangles"],
                    "material": {
                        "glb_coat": mat["coat_weight"],
                        "glb_anisotropy": mat["specular_roughness_anisotropy"],
                        "glb_sheen": mat["fuzz_color"],
                        "specular_ior": mat["specular_ior"],
                        "specular_roughness": mat["specular_roughness"],
                        "denier": mat["stocking_ext"]["denier"],
                        "stretch_power": mat["stocking_ext"]["stretch_power"],
                        "fresnel_beta": mat["stocking_ext"]["fresnel_beta"],
                        "absorption_k": mat["stocking_ext"]["absorption_k"],
                    },
                    "samples": samples_out,
                }
                args.write_report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

        check_knit_axis_opt_in(settings, abi, loaded_lib, frozen_recipe)
        settings = check_render_budget_opt_in(settings, abi, recipe, frozen_recipe, loaded_lib, tmp)

        # 4. Selected body with non-trivial object transform + unrelated objects
        body = load_obj_z_up(BUNDLED_OBJ, "TestBody")
        bpy.context.scene.unit_settings.system = "METRIC"
        bpy.context.scene.unit_settings.scale_length = 0.01
        body.location = Vector((120.0, -50.0, 35.0))
        body.rotation_euler = (0.0, 0.0, 0.6)
        body.scale = Vector((115.0, 105.0, 120.0))
        bpy.context.view_layer.update()
        body_matrix_before = body.matrix_world.copy()
        body_vert_count_before = len(body.data.vertices)

        bpy.ops.mesh.primitive_cube_add(location=(-2.0, 1.5, 0.5))
        ref_cube = bpy.context.active_object
        ref_cube.name = "ReferenceCube"
        light_data = bpy.data.lights.new("StudioLight", type="AREA")
        light_obj = bpy.data.objects.new("StudioLight", light_data)
        bpy.context.scene.collection.objects.link(light_obj)

        bpy.ops.object.select_all(action="DESELECT")
        body.select_set(True)
        bpy.context.view_layer.objects.active = body
        settings.body_mode = "SELECTED_MESH"
        # The loaded file used completely different axes/units and an external path.
        # Only Blender's selected object is authoritative; never open this path.
        foreign = json.loads(FIXTURE_RECIPE.read_text(encoding="utf-8"))
        foreign["body_input"] = {"orientation": "y_up_positive_z", "units": "cm"}
        foreign["body_mesh_path"] = "not-a-blender-body.obj"
        foreign.setdefault("export", {})["fit_basis"] = "target_neutral"
        foreign_path = tmp / "foreign.rsk.json"
        foreign_path.write_text(json.dumps(foreign), encoding="utf-8")
        assert "FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(foreign_path))
        assert settings.use_exact_recipe_json
        # A malformed nested UI field must leave the previous recipe and controls untouched.
        invalid_path = tmp / "invalid.rsk.json"
        invalid = json.loads(json.dumps(foreign))
        invalid["textile"]["denier"] = []
        invalid_path.write_text(json.dumps(invalid), encoding="utf-8")
        before_invalid = (settings.recipe_json, settings.denier, settings.s_end)
        try:
            bpy.ops.reachin.load_recipe_json(filepath=str(invalid_path))
            raise AssertionError("Expected invalid panel recipe rejection")
        except RuntimeError:
            pass
        assert before_invalid == (settings.recipe_json, settings.denier, settings.s_end)
        bpy.ops.ed.undo_push(message="Before first selected-body generation")
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        bpy.ops.ed.undo_push(message="After first selected-body generation")

        stock_obj = body.reachin_stockings.generated_object
        assert stock_obj is not None and stock_obj.type == "MESH"
        assert stock_obj.reachin_stockings.source_object == body
        assert body.matrix_world == body_matrix_before
        assert len(body.data.vertices) == body_vert_count_before
        assert "ReferenceCube" in bpy.data.objects and "StudioLight" in bpy.data.objects
        for rr in range(4):
            for cc in range(4):
                assert_close(stock_obj.matrix_world[rr][cc], body_matrix_before[rr][cc], 1e-5, "matrix_world")
        # Independent range check in the actual posed world space, not metadata readback only.
        from mathutils.bvhtree import BVHTree
        body_surface = BVHTree.FromPolygons([body.matrix_world @ v.co for v in body.data.vertices],
            [tuple(p.vertices) for p in body.data.polygons])
        distances_m = sorted(body_surface.find_nearest(stock_obj.matrix_world @ v.co)[3] * 0.01
                             for v in stock_obj.data.vertices)
        assert distances_m[len(distances_m)//2] < 0.02, "Stocking does not fit the selected body in world space"

        effective = json.loads(stock_obj.reachin_stockings.recipe_json)
        actual_alignment = json.loads(stock_obj["reachin_stockings_meta"])["alignment"]
        assert_close(actual_alignment["meters_per_position_unit"], 1.0, 1e-9, "input metres")
        assert effective["body_input"] == {"orientation": "z_up_negative_y", "units": "m"}
        assert "body_mesh_path" not in effective and effective["body_mesh_required"] is True
        # Independent reference: explicitly supply canonical Y-up metres, then
        # undo the alignment and place each output in the selected Blender body.
        # This avoids relying on the add-on's own normalization metadata.
        reference_recipe = json.loads(json.dumps(effective))
        reference_recipe["body_input"] = {"orientation": "y_up_positive_z", "units": "m"}
        unit_m = bpy.context.scene.unit_settings.scale_length
        sx, sy, sz = [math.sqrt(sum(float(body.matrix_world[r][c])**2 for r in range(3))) * unit_m
                      for c in range(3)]
        assert_close(sx, 1.15, 1e-6, "physical x scale")
        assert_close(sy, 1.05, 1e-6, "physical y scale")
        assert_close(sz, 1.20, 1e-6, "physical z scale")
        body_m = []
        for vertex in body.data.vertices:
            xx, yy, zz = vertex.co
            body_m.extend((xx * sx, zz * sz, -yy * sy))
        body.data.calc_loop_triangles()
        triangles = [int(i) for tri in body.data.loop_triangles for i in tri.vertices]
        with abi.generate_static_assets(loaded_lib, json.dumps(reference_recipe), body_m, triangles) as handle:
            independent = handle.lod0_mesh()
            align = handle.alignment()["positions_from_canonical"]
            unalign = Matrix([align[i::4] for i in range(4)])
            assert len(independent["positions"]) == len(stock_obj.data.vertices)
            for pv, vertex in zip(independent["positions"], stock_obj.data.vertices):
                xx, cy, cz = unalign @ Vector(pv)
                expected_local = Vector((xx / sx, -cz / sy, cy / sz))
                world_error_m = ((body.matrix_world @ expected_local)
                                 - (stock_obj.matrix_world @ vertex.co)).length * 0.01
                assert_close(world_error_m, 0.0, 2e-5, "independent selected world position")
            actual_indices = [v for p in stock_obj.data.polygons for v in p.vertices]
            assert actual_indices == independent["indices"], "selected mesh winding/index sequence differs"

        first_verts = len(stock_obj.data.vertices)
        first_engine_receipt = engine_capability_snapshot(stock_obj)
        first_mesh_count = len([o for o in bpy.data.objects if o.name.startswith("TestBody_Stocking")])
        assert first_mesh_count == 1

        old_mesh = stock_obj.data
        old_recipe = stock_obj.reachin_stockings.recipe_json
        # Duplicated source carries Blender's copied pointer; it must get its own separate result.
        duplicate = body.copy()
        bpy.context.scene.collection.objects.link(duplicate)
        bpy.ops.object.select_all(action="DESELECT")
        duplicate.select_set(True)
        bpy.context.view_layer.objects.active = duplicate
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        duplicate_result = duplicate.reachin_stockings.generated_object
        assert duplicate_result != stock_obj and duplicate_result.reachin_stockings.source_object == duplicate
        assert body.reachin_stockings.generated_object == stock_obj and stock_obj.data == old_mesh
        bpy.data.objects.remove(duplicate_result, do_unlink=True)
        bpy.data.objects.remove(duplicate, do_unlink=True)
        body.select_set(True)
        bpy.context.view_layer.objects.active = body

        # Inject a failed host-side build, after ABI generation but before publishing the new mesh.
        before_ids = ({o.as_pointer() for o in bpy.data.objects}, {m.as_pointer() for m in bpy.data.meshes})
        prepare = materials.on_stocking_generated
        def fail_prepare(*args, **kwargs):
            raise ValueError("injected stage failure")
        try:
            materials.on_stocking_generated = fail_prepare
            try:
                bpy.ops.reachin.generate_stocking()
                raise AssertionError("Expected staging failure")
            except RuntimeError as exc:
                assert "injected stage failure" in str(exc)
        finally:
            materials.on_stocking_generated = prepare
        assert stock_obj.data == old_mesh and stock_obj.reachin_stockings.recipe_json == old_recipe
        assert before_ids == ({o.as_pointer() for o in bpy.data.objects}, {m.as_pointer() for m in bpy.data.meshes})

        body.scale.x *= -1
        bpy.context.view_layer.update()
        try:
            bpy.ops.reachin.generate_stocking()
            raise AssertionError("Expected explicit reflected-transform rejection")
        except RuntimeError as exc:
            assert "reflected" in str(exc) and stock_obj.data == old_mesh
        body.scale.x *= -1
        bpy.context.view_layer.update()

        # 5. Modify recipe, rebuild in place (no duplicates), then undo
        settings.cut_type = "knee_high"
        settings.s_end = 0.48
        settings.denier = 40.0
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        bpy.ops.ed.undo_push(message="After knee_high rebuild")
        assert len([o for o in bpy.data.objects if o.name.startswith("TestBody_Stocking")]) == 1
        second_verts = len(stock_obj.data.vertices)
        assert second_verts != first_verts, "Rebuild with knee_high must change vertex count"

        assert "FINISHED" in bpy.ops.ed.undo()
        restored_stock = bpy.data.objects["TestBody_Stocking"]
        assert len(restored_stock.data.vertices) == first_verts, "Undo must restore original mesh"
        assert engine_capability_snapshot(restored_stock) == first_engine_receipt

        # 6. Invalid selection & error path must preserve last valid stocking
        bpy.ops.object.select_all(action="DESELECT")
        light_obj = bpy.data.objects["StudioLight"]
        light_obj.select_set(True)
        bpy.context.view_layer.objects.active = light_obj
        try:
            bpy.ops.reachin.generate_stocking()
            raise AssertionError("Expected RuntimeError on invalid selection")
        except RuntimeError as exc:
            assert "LIGHT" in str(exc), str(exc)
        assert len(bpy.data.objects["TestBody_Stocking"].data.vertices) == first_verts

        # 7. Save & reopen .blend, verify links and in-place rebuild after reopen
        blend_path = tmp / "addon_test.blend"
        assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(blend_path))
        assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(blend_path))
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""

        assert abi.discover_library().resolve() == packaged
        reopened_body = bpy.data.objects["TestBody"]
        reopened_stock = reopened_body.reachin_stockings.generated_object
        assert reopened_stock is not None and reopened_stock.reachin_stockings.source_object == reopened_body
        assert len(reopened_stock.data.vertices) == first_verts
        assert engine_capability_snapshot(reopened_stock) == first_engine_receipt
        print("BLENDER_INSTALLED_ENGINE_CAPABILITY_RECEIPT_PASS")

        bpy.ops.object.select_all(action="DESELECT")
        reopened_stock.select_set(True)
        bpy.context.view_layer.objects.active = reopened_stock
        bpy.context.scene.reachin_stockings.body_mode = "SELECTED_MESH"
        bpy.context.scene.reachin_stockings.cut_type = "ankle"
        bpy.context.scene.reachin_stockings.s_end = 0.24
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        assert len([o for o in bpy.data.objects if o.name.startswith("TestBody_Stocking")]) == 1
        assert len(reopened_stock.data.vertices) != first_verts

    print(
        f"BLENDER_ADDON_V1_PASS blender={bpy.app.version_string} "
        f"verts={len(positions)} tris={len(indices)//3} crc32={idx_crc} "
        f"selected_verts={first_verts} rebuilt_verts={second_verts}"
    )


if __name__ == "__main__":
    main()
