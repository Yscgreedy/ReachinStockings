"""Native selected-body cuff acceptance (#49), using the bundled CC0 anatomy."""

from __future__ import annotations

import argparse
import copy
import json
import math
import os
from pathlib import Path
import runpy
import statistics
import subprocess
import sys
import tempfile

import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

ADDON_TEST = Path(__file__).resolve().with_name("test_blender_addon.py")
# Share the CC0 fixture location and Blender +Z/-Y OBJ loader with native acceptance.
FIXTURES = runpy.run_path(str(ADDON_TEST))
BAND = (0.630, 0.655)
SIGN_EPS_M = 0.0002


def select(obj):
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.context.view_layer.update()


def signature(obj):
    return obj.data.as_pointer(), tuple(tuple(row) for row in obj.matrix_world), tuple(
        tuple(v.co) for v in obj.data.vertices
    ), tuple(tuple(p.vertices) for p in obj.data.polygons)


def geometry_signature(obj):
    mesh = obj.data
    return (
        tuple(tuple(v.co) for v in mesh.vertices),
        tuple(tuple(p.vertices) for p in mesh.polygons),
        tuple(tuple(uv.uv) for uv in mesh.uv_layers["UVMap"].data),
    )


def build_stocking(body, authored_path, authored_basis, expected_policy, expected_basis):
    select(body)
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "SELECTED_MESH"
    settings.rebuild_material = False
    assert bpy.ops.reachin.load_recipe_json(filepath=str(authored_path)) == {"FINISHED"}
    assert bpy.ops.reachin.generate_stocking() == {"FINISHED"}
    result = body.reachin_stockings.generated_object
    assert result and result.reachin_stockings.source_object == body
    assert result != body and result.data != body.data
    assert result.matrix_world == body.matrix_world
    assert [obj for obj in bpy.context.scene.objects
            if obj.reachin_stockings.source_object == body] == [result]
    authored = json.loads(settings.recipe_json)
    assert settings.use_exact_recipe_json
    assert settings.recipe_json == authored_path.read_text(encoding="utf-8")
    assert authored["export"]["fit_basis"] == authored_basis
    actual = json.loads(result.reachin_stockings.recipe_json)
    assert authored["silhouette"]["thigh_squish"] == actual["silhouette"]["thigh_squish"] == 0.95
    assert actual["export"]["fit_basis"] == expected_basis
    meta = json.loads(result["reachin_stockings_meta"])
    assert meta["fit_policy"] == expected_policy and meta["effective_fit_basis"] == expected_basis
    return result


def compare_diagnostic(executable, temp, body, stocking, geometry):
    """Read #80's actual report and prove its LOD0 order in Blender, not by counts alone."""
    positions, indices, _scale = geometry.extract_static_body_mesh(body)
    body_path = temp / "source.json"
    body_path.write_text(json.dumps({
        "positions": [positions[i:i + 3] for i in range(0, len(positions), 3)],
        "triangle_indices": indices,
    }), encoding="utf-8")
    recipe_path = temp / "effective.rsk.json"
    recipe_path.write_text(stocking.reachin_stockings.recipe_json, encoding="utf-8")
    proc = subprocess.run(
        [str(executable), str(recipe_path), "--mesh", str(body_path), "--compare-neutral"],
        check=True, capture_output=True, text=True, timeout=120,
    )
    report = json.loads(proc.stdout)
    assert (report["schema"], report["version"], report["lod"]) == ("reachin.cuff_handoff", 1, 0)
    assert report["fit_basis"] == "target_neutral" and report["body"]["source"] == "caller_mesh"
    assert report["endpoint_status"] == "available" and report["cuff_vertex_count"] > 30
    assert report["contact"]["status"] == "available"
    assert report["contact"]["mesher_envelope_offset_m"] is None
    mesh = stocking.data
    canon = Matrix(json.loads(stocking["reachin_stockings_meta"])["canonical_from_local"])
    rows = report["vertices"]
    assert len(rows) == len(mesh.vertices)
    assert [i for p in mesh.polygons for i in p.vertices] == report["triangle_indices"]
    errors = [(canon @ v.co - Vector(row["position_m"])).length
              for v, row in zip(mesh.vertices, rows)]
    assert max(errors) < 0.00002
    params = mesh.attributes["reachin_s_param"].data
    uv = mesh.uv_layers["UVMap"].data
    assert all(abs(attr.value - row["s_parameter"]) < 1e-6
               for attr, row in zip(params, rows))
    assert all((uv[loop.index].uv - Vector(rows[loop.vertex_index]["uv_bottom_left"])).length < 2e-6
               for loop in mesh.loops)
    deltas = [Vector(v["preview_minus_target_neutral_position_m"]).length
              for v in rows if v["in_cuff"]]
    assert max(deltas) > 0.001, "Fixture must activate the optional preview deformation"
    return {
        "cuff_vertices": report["cuff_vertex_count"],
        "native_position_max_error_m": max(errors),
        "preview_endpoint_max_delta_m": max(deltas),
        "contact_status": report["contact"]["status"],
    }


def make_indented(neutral, stocking):
    """Author a local 3 mm nominal inset; it is neither a simulation nor body calibration."""
    obj = neutral.copy()
    obj.data = neutral.data.copy()
    obj.name = "CC0_PreIndented"
    bpy.context.scene.collection.objects.link(obj)
    # The copy shares host settings including pointer properties; never share the generated link.
    obj.reachin_stockings.generated_object = None
    obj.location.x += 1.0
    params = stocking.data.attributes["reachin_s_param"].data
    middle = statistics.median(v.co.z for v, s in zip(stocking.data.vertices, params)
                               if BAND[0] <= s.value <= BAND[1])
    normals = [v.normal.copy() for v in obj.data.vertices]
    moves = []
    for v, n in zip(obj.data.vertices, normals):
        t = (v.co.z - middle) / 0.018
        if abs(t) < 3.0:
            before = v.co.copy()
            v.co -= n * (0.003 * math.exp(-0.5 * t * t))
            moves.append((v.co - before).length)
    obj.data.update()
    bpy.context.view_layer.update()
    assert len(moves) > 20 and 0.001 < max(moves) <= 0.00301
    return obj, {"moved_vertices": len(moves), "max_fixture_move_m": max(moves)}


def cuff_metrics(body, stocking):
    """Sample actual meshes; signed nearest-normal values are not volumetric penetration."""
    bm, mesh = body.data, stocking.data
    bm.calc_loop_triangles()
    body_tree = BVHTree.FromPolygons(
        [body.matrix_world @ v.co for v in bm.vertices],
        [tuple(t.vertices) for t in bm.loop_triangles], all_triangles=True,
    )
    coords = [stocking.matrix_world @ v.co for v in mesh.vertices]
    params = mesh.attributes["reachin_s_param"].data
    ids = {i for i, v in enumerate(params) if BAND[0] <= v.value <= BAND[1]}
    assert len(ids) > 30 and all(math.isfinite(x) for p in coords for x in p)
    faces = [tuple(p.vertices) for p in mesh.polygons
             if BAND[0] <= sum(params[i].value for i in p.vertices) / 3.0 <= BAND[1]]
    assert len(faces) > 20
    samples = [coords[i] for i in sorted(ids)]
    signed = []
    unsigned = []
    for q in samples:
        nearest, normal, _, distance = body_tree.find_nearest(q)
        assert nearest is not None and normal is not None and math.isfinite(distance)
        signed.append((q - nearest).dot(normal))
        unsigned.append(distance)
    local = [mesh.vertices[i].co for i in ids]
    split_x = statistics.median(p.x for p in local)
    sides = ([v for v in local if v.x < split_x], [v for v in local if v.x >= split_x])
    spans = [
        [max(v[k] for v in side) - min(v[k] for v in side) for k in (0, 1)]
        for side in sides
    ]
    return {
        "vertices": len(ids),
        "triangles": len(faces),
        "median_nearest_m": statistics.median(unsigned),
        "median_nearest_normal_signed_m": statistics.median(signed),
        "min_nearest_normal_signed_m": min(signed),
        "inside_proxy_fraction_below_minus_0_2mm": sum(x < -SIGN_EPS_M for x in signed) / len(signed),
        "bvh_triangle_overlap_pairs": len(
            BVHTree.FromPolygons(coords, faces, all_triangles=True).overlap(body_tree)
        ),
        "cuff_xy_span_m_by_side": spans,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cuff-handoff", type=Path, required=True)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    executable = args.cuff_handoff.resolve(strict=True)
    # CI runs after the existing gate installed the ZIP into an isolated profile.
    # Refuse a preference or environment override: exercise that installed shared core.
    assert not os.environ.get("REACHIN_FFI_LIB")
    assert bpy.ops.wm.read_factory_settings(use_empty=True) == {"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings") == {"FINISHED"}
    from reachin_stockings import abi, geometry

    prefs = bpy.context.preferences.addons["reachin_stockings"].preferences
    assert not prefs.library_path
    plat, lib_name = abi.platform_lib_subpath()
    assert abi.discover_library().resolve() == Path(abi.__file__).resolve().parent / "lib" / plat / lib_name

    bpy.context.scene.unit_settings.scale_length = 1.0
    neutral = FIXTURES["load_obj_z_up"](FIXTURES["BUNDLED_OBJ"], "CC0_Neutral")
    neutral_before = signature(neutral)
    authored = json.loads(FIXTURES["FIXTURE_RECIPE"].read_text(encoding="utf-8"))
    authored["silhouette"]["thigh_squish"] = 0.95
    authored["export"].update(
        fit_basis="preview_shape", export_lods=False, export_body_squish_morph=False,
        macro_resolution=256, micro_resolution=64,
    )
    with tempfile.TemporaryDirectory() as scratch:
        temp = Path(scratch)
        preview_path, neutral_path = temp / "preview.rsk.json", temp / "as-is.rsk.json"
        preview_path.write_text(json.dumps(authored), encoding="utf-8")
        as_is = copy.deepcopy(authored)
        as_is["export"]["fit_basis"] = "target_neutral"
        neutral_path.write_text(json.dumps(as_is), encoding="utf-8")

        neutral_fit = build_stocking(
            neutral, preview_path, "preview_shape", "selected_as_supplied", "target_neutral",
        )
        neutral_metrics = cuff_metrics(neutral, neutral_fit)
        neutral_proof = compare_diagnostic(executable, temp, neutral, neutral_fit, geometry)

        indented, inset_stats = make_indented(neutral, neutral_fit)
        indented_before = signature(indented)
        safe = build_stocking(
            indented, preview_path, "preview_shape", "selected_as_supplied", "target_neutral",
        )
        assert safe != neutral_fit
        safe_signature = geometry_signature(safe)
        safe_metrics = cuff_metrics(indented, safe)
        safe_proof = compare_diagnostic(executable, temp, indented, safe, geometry)
        for metrics in (neutral_metrics, safe_metrics):
            assert metrics["inside_proxy_fraction_below_minus_0_2mm"] == 0
            assert metrics["bvh_triangle_overlap_pairs"] == 0

        assert build_stocking(
            indented, neutral_path, "target_neutral", "selected_as_supplied", "target_neutral",
        ) == safe
        assert geometry_signature(safe) == safe_signature, "Explicit neutral must equal guarded preview"

        # Deliberately opt in on the wrong source to activate the double-indent negative control.
        indented.reachin_stockings.allow_preview_indentation = True
        assert not neutral.reachin_stockings.allow_preview_indentation
        assert build_stocking(indented, preview_path, "preview_shape", "recipe", "preview_shape") == safe
        legacy_metrics = cuff_metrics(indented, safe)
        assert geometry_signature(safe) != safe_signature
        assert legacy_metrics["inside_proxy_fraction_below_minus_0_2mm"] > (
            safe_metrics["inside_proxy_fraction_below_minus_0_2mm"] + 0.05
        ), "Legacy negative control must measurably move the cuff inside the indented source"
        assert legacy_metrics["bvh_triangle_overlap_pairs"] > 0

        indented.reachin_stockings.allow_preview_indentation = False
        assert build_stocking(
            indented, preview_path, "preview_shape", "selected_as_supplied", "target_neutral",
        ) == safe
        assert geometry_signature(safe) == safe_signature, "Repeated as-supplied fit must not accumulate"
        assert neutral.reachin_stockings.generated_object == neutral_fit
        assert signature(neutral) == neutral_before and signature(indented) == indented_before

    print("BLENDER_CUFF_FIT_PASS " + json.dumps({
        "schema": "reachin.blender_cuff_fit_v1",
        "blender": bpy.app.version_string,
        "scope": "CC0 static bind surface, sampled geometric proxies only",
        "band_s": BAND,
        "fixture_inset": inset_stats,
        "neutral": {"metrics": neutral_metrics, "cuff_handoff": neutral_proof},
        "pre_indented": {"metrics": safe_metrics, "cuff_handoff": safe_proof},
        "deliberate_double_indent_control": legacy_metrics,
        "source_geometry_unchanged": True,
        "repeat_is_exact": True,
    }, allow_nan=False))


if __name__ == "__main__":
    main()
