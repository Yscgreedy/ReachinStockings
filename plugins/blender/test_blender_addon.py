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
import json
import math
import runpy
import struct
import sys
import tempfile
import zlib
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
    if abs(actual - expected) > tol:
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


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--write-report", type=Path, default=None)
    args = parser.parse_args(argv)

    lib_path = args.lib.resolve()
    assert lib_path.is_file(), f"Missing shared library: {lib_path}"

    # 1. Package & install cleanly in isolated BLENDER_USER_RESOURCES
    builder = runpy.run_path(str(Path(__file__).resolve().parent / "build_zip.py"))
    with tempfile.TemporaryDirectory() as tmpdir:
        tmp = Path(tmpdir)
        zip_path = builder["build_zip"](tmp / "reachin_stockings.zip", lib_path)
        assert "FINISHED" in bpy.ops.preferences.addon_install(filepath=str(zip_path), overwrite=True)
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")
        assert "FINISHED" in bpy.ops.preferences.addon_disable(module="reachin_stockings")
        assert "FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings")

        from reachin_stockings import abi

        # 2. Missing library & ABI mismatch error handling
        prefs = bpy.context.preferences.addons["reachin_stockings"].preferences
        prefs.library_path = str(tmp / "does_not_exist.dylib")
        try:
            abi.load_library(prefs.library_path)
            raise AssertionError("Expected missing_library error")
        except abi.ReachinAbiError as exc:
            assert exc.kind == "missing_library", exc.kind

        prefs.library_path = str(lib_path)
        loaded_lib, _, lib_info = abi.load_library(prefs.library_path)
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
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = str(lib_path)
        settings = bpy.context.scene.reachin_stockings
        settings.body_mode = "BUNDLED_MANNEQUIN"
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
            lod0 = handle.lod0_mesh()
            mat = handle.material()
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
                samples_out.append(
                    {
                        "region": region,
                        "side": side,
                        "corner": corner,
                        "position_m": pos,
                        "normal": nrm,
                        "tangent": list(lod0["tangents"][vi]),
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

        # 4. Selected body with non-trivial object transform + unrelated objects
        body = load_obj_z_up(BUNDLED_OBJ, "TestBody")
        body.location = Vector((1.2, -0.5, 0.35))
        body.rotation_euler = (0.0, 0.0, 0.6)
        body.scale = Vector((1.15, 1.15, 1.15))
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
        settings.fit_basis = "target_neutral"
        settings.use_exact_recipe_json = False
        bpy.ops.ed.undo_push(message="Before first selected-body generation")
        assert "FINISHED" in bpy.ops.reachin.generate_stocking()
        bpy.ops.ed.undo_push(message="After first selected-body generation")

        stock_obj = body.reachin_stockings.generated_object
        assert stock_obj is not None and stock_obj.type == "MESH"
        assert stock_obj.reachin_stockings.source_object == body
        assert body.matrix_world == body_matrix_before
        assert len(body.data.vertices) == body_vert_count_before
        assert "ReferenceCube" in bpy.data.objects and "StudioLight" in bpy.data.objects
        assert (stock_obj.matrix_world.translation - body.matrix_world.translation).length < 1e-5
        first_verts = len(stock_obj.data.vertices)
        first_mesh_count = len([o for o in bpy.data.objects if o.name.startswith("TestBody_Stocking")])
        assert first_mesh_count == 1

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

        # 6. Invalid selection & error path must preserve last valid stocking
        bpy.ops.object.select_all(action="DESELECT")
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
        bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = str(lib_path)

        reopened_body = bpy.data.objects["TestBody"]
        reopened_stock = reopened_body.reachin_stockings.generated_object
        assert reopened_stock is not None and reopened_stock.reachin_stockings.source_object == reopened_body
        assert len(reopened_stock.data.vertices) == first_verts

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
