"""Native Blender inspection for the isolated #50 knee drive demonstration."""
import argparse
import json
import math
from pathlib import Path
import sys

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree


POSES = ("straight", "bent_kinematic", "bent_solved")
SAMPLE_MM = 2.0
MESH_AREA_EPS_M2 = 1e-11
INWARD_LIMIT_M = -0.0001


def require(ok, message):
    if not ok:
        raise ValueError(message)


def canonical_to_blender(p):
    require(len(p) == 3 and all(math.isfinite(v) for v in p), "Non-finite point")
    x, y, z = p
    return x, -z, y


def native_mesh(name, positions, triangles, uv=None):
    require(bool(positions and triangles), "An input mesh is empty")
    require(all(len(t) == 3 and len(set(t)) == 3
                and all(isinstance(i, int) and 0 <= i < len(positions) for i in t)
                for t in triangles), "Invalid triangle indices")
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([canonical_to_blender(point) for point in positions], [], triangles)
    require(not mesh.validate(verbose=False), f"Blender repaired mesh {name}")
    mesh.update()
    want = [tuple(tri) for tri in triangles]
    require([tuple(poly.vertices) for poly in mesh.polygons] == want,
            f"Triangle order or winding changed for {name}")
    if uv is not None:
        require(len(uv) == len(positions) and all(len(t) == 2 and all(map(math.isfinite, t)) for t in uv),
                "Invalid UV")
        layer = mesh.uv_layers.new(name="StockingUV")
        for loop in mesh.loops:
            layer.data[loop.index].uv = uv[loop.vertex_index]
        require(all((layer.data[j.index].uv - Vector(uv[j.vertex_index])).length < 1e-6
                    for j in mesh.loops), "UV readback mismatch")
        require(max((mesh.vertices[i].co - Vector(canonical_to_blender(p))).length
                    for i, p in enumerate(positions)) < 1e-6, "Position readback mismatch")
    return mesh


def angle_strain(mesh, polygon, metres):
    """Independent deformation-gradient calculation on Blender-native floats."""
    corners = tuple(polygon.loop_indices)
    source = [mesh.uv_layers.active.data[i].uv for i in corners]
    p, q, r = [mesh.vertices[mesh.loops[i].vertex_index].co for i in corners]
    ax, ay = ((source[1][i] - source[0][i]) * metres[i] for i in (0, 1))
    bx, by = ((source[2][i] - source[0][i]) * metres[i] for i in (0, 1))
    det = ax * by - ay * bx
    if not math.isfinite(det) or abs(det) <= 1e-6 * math.hypot(ax, ay) * math.hypot(bx, by):
        return None
    u = ((q - p) * by - (r - p) * ay) / det
    v = ((r - p) * ax - (q - p) * bx) / det
    hoop, axial, area = u.length, v.length, u.cross(v).length
    if not all(map(math.isfinite, (hoop, axial, area))) or min(hoop, axial) < 1e-5 or area <= 1e-5 * hoop * axial:
        return None
    shear = u.dot(v) / (hoop * axial)
    if not math.isfinite(shear):
        return None
    return hoop, axial, max(-1.0, min(1.0, shear)), area


def near_array(got, expected, message):
    require(got is not None and len(got) == len(expected)
            and all(math.isfinite(a) and math.isfinite(b)
                    and math.isclose(a, b, rel_tol=6e-5, abs_tol=6e-5)
                    for a, b in zip(got, expected)), message)


def compare_fields(meshes, faces, reference, free, s, uv, region):
    require(len(faces) == len(meshes[0].polygons), "Face metadata length mismatch")
    positive = below_relaxed = invalid = 0
    patch = []
    for n, row in enumerate(faces):
        ids = meshes[0].polygons[n].vertices
        axes = [(abs(s[i] - region["midpoint_s"]) - region["half_span_s"],
                 math.cos(math.tau * uv[i][0]) - region["posterior_cos_max"]) for i in ids]
        # Rust consumes f32 UVs and trigonometry; near a sharp patch edge either
        # ownership is possible within numerical round-off, but never fake validity outside it.
        supported = all(free[i] for i in ids)
        max_margin = max(max(x) for x in axes)
        if not supported or max_margin > 1e-6:
            require(row["status"] == "outside_patch", f"Patch leaked at face {n}")
        elif max_margin < -1e-6:
            require(row["status"] != "outside_patch", f"Patch missing face {n}")
        if row["status"] == "outside_patch":
            require(row["strain"] is None, f"Unexpected strain outside patch at face {n}")
            continue
        measured = [angle_strain(mesh, mesh.polygons[n], reference) for mesh in meshes]
        if row["status"] == "degenerate_or_undefined_strain":
            require(row["strain"] is None and any(s is None for s in measured),
                    f"Defined native strain suppressed at face {n}")
            invalid += 1
            continue
        require(row["status"] == "valid" and row["strain"] is not None
                and len(row["strain"]) == len(meshes), f"Missing or invalid pose strain at {n}")
        patch.append(n)
        for mesh, got, expected in zip(meshes, measured, row["strain"]):
            near_array(got, expected, f"Native strain mismatch at {mesh.name} face {n}")
        a, b, c = [s[1] for s in row["strain"]]
        near_array([max(0.0, 1.0 - x / a) for x in (b, c)], row["axial_pose_shortening"],
                   f"Wrong pose shortening at {n}")
        near_array([max(0.0, 1.0 - x) for x in (b, c)], row["axial_compression_below_relaxed"],
                   f"Wrong relaxed compression at {n}")
        positive += row["axial_pose_shortening"][0] > 0.001
        below_relaxed += row["axial_compression_below_relaxed"][0] > 0.001
    return patch, positive, below_relaxed, invalid


def tangent_audit(mesh, reference):
    mesh.calc_tangents(uvmap="StockingUV")
    geodegenerate = uv_or_metric_invalid = unusable_tangent = checked = 0
    for poly in mesh.polygons:
        geodegenerate += poly.area <= MESH_AREA_EPS_M2
        if angle_strain(mesh, poly, reference) is None:
            uv_or_metric_invalid += 1
            continue
        for i in poly.loop_indices:
            loop = mesh.loops[i]
            normal = mesh.corner_normals[i].vector
            tangent = loop.tangent
            checked += 1
            unusable_tangent += not (
                all(math.isfinite(x) for x in (*normal, *tangent, loop.bitangent_sign))
                and math.isclose(tangent.length, 1.0, abs_tol=1e-4)
                and abs(tangent.dot(normal)) < 1e-4
                and abs(loop.bitangent_sign) == 1.0
            )
    return {"geometrically_degenerate_faces": geodegenerate,
            "undefined_uv_or_metric_faces": uv_or_metric_invalid,
            "checked_tangent_loops": checked, "invalid_checked_tangent_loops": unusable_tangent}


def body_audit(garment, body, faces):
    points = [v.co.copy() for v in garment.vertices]
    polygons = [tuple(garment.polygons[i].vertices) for i in faces]
    body_bvh = BVHTree.FromPolygons([v.co.copy() for v in body.vertices],
                                   [tuple(p.vertices) for p in body.polygons], all_triangles=True)
    patch_bvh = BVHTree.FromPolygons(points, polygons, all_triangles=True)
    overlap_faces = {a for a, _ in patch_bvh.overlap(body_bvh)}
    nodes = sorted({i for tri in polygons for i in tri})
    samples = [points[i] for i in nodes] + [garment.polygons[i].center.copy() for i in faces]
    values = []
    for point in samples:
        hit, normal, _, _ = body_bvh.find_nearest(point)
        require(hit is not None and normal is not None, "No nearest point on posed body")
        values.append((point - hit).dot(normal))
    return {"bvh_overlapping_patch_faces": len(overlap_faces),
            "sample_count": len(values),
            "inward_samples_over_0_1mm": sum(value < INWARD_LIMIT_M for value in values),
            "min_nearest_surface_normal_offset_mm": 1000.0 * min(values)}


def silhouette(mesh, axis_a, axis_b, origin):
    """Fixed-grid, unoccluded orthographic triangle coverage, not a rendered photo."""
    pitch = SAMPLE_MM / 1000.0
    projected = [(v.co[axis_a] / pitch - origin[0], v.co[axis_b] / pitch - origin[1])
                 for v in mesh.vertices]
    occupied = set()
    for p in mesh.polygons:
        a, b, c = [projected[i] for i in p.vertices]
        ux, uy = b[0] - a[0], b[1] - a[1]
        vx, vy = c[0] - a[0], c[1] - a[1]
        det = ux * vy - uy * vx
        if abs(det) < 1e-10:
            continue
        for y in range(math.floor(min(a[1], b[1], c[1])), math.ceil(max(a[1], b[1], c[1]))):
            dy = y + 0.5 - a[1]
            for x in range(math.floor(min(a[0], b[0], c[0])), math.ceil(max(a[0], b[0], c[0]))):
                dx = x + 0.5 - a[0]
                u = (dx * vy - dy * vx) / det
                v = (ux * dy - uy * dx) / det
                if min(u, v, 1.0 - u - v) >= -1e-8:
                    occupied.add((x, y))
    return occupied


def projection_receipts(meshes):
    out = {}
    for name, axes in (("front", (0, 2)), ("side", (1, 2))):
        origin = [math.floor(min(v.co[axis] for m in meshes for v in m.vertices) * 1000.0 / SAMPLE_MM)
                  for axis in axes]
        a, b, c = [silhouette(m, *axes, origin) for m in meshes]
        out[name] = {"occupied_samples": list(map(len, (a, b, c))),
                     "straight_vs_bent_solved_xor_samples": len(a ^ c),
                     "bent_kinematic_vs_solved_xor_samples": len(b ^ c)}
    return out


def inspect(data, frozen):
    require(data["format"] == "reachin.wrinkle-drive-v1", "Unsupported format")
    if data["status"] == "reference_unavailable":
        require(not frozen and all(data[key] is None for key in ("geometry", "reference", "faces")),
                "Unexpected missing reference or invalid fallback")
        return {"status": "reference_unavailable", "blender": bpy.app.version_string}, []
    require(data["status"] == "available" and tuple(data["pose_order"]) == POSES
            and data["coordinate_system"] == "right_handed_y_up_metres"
            and data["uv_convention"] == "lower_left_keep_unwrapped_u", "Invalid coordinate contract")
    geo = data["geometry"]
    metres = data["reference"]["metres_per_uv"]
    require(len(metres) == 2 and all(math.isfinite(x) and x > 0 for x in metres),
            "Invalid relaxed reference")
    if frozen:
        require(data["mannequin"] == "builtin_cc0_female_lower"
                and data["reference"]["source"] == "nominal"
                and data["reference"]["measured_wrinkle_calibration"] is False
                and len(geo["triangles"]) == 5306
                and math.isclose(data["solver"]["bend_time_seconds"], 0.9, abs_tol=1e-5)
                and math.isclose(data["solver"]["knee_bend"], 1.0, abs_tol=1e-6),
                "Wrong frozen #60 sample/pose")
        near_array(data["cut_bounds_s"], [0.0, 0.66], "Wrong frozen #60 cut")
        near_array(metres, [0.240, 0.600 / 0.66], "Wrong frozen #60 relaxed chart size")
        near_array(data["reference"]["wales_courses_per_uv"], [480.0, 2160.0 / 0.66],
                   "Wrong frozen #60 chart frequency")
    require(len(geo["positions_by_pose_m"]) == len(POSES), "Wrong pose count")
    meshes = [native_mesh(name, pts, geo["triangles"], geo["uv"])
              for name, pts in zip(POSES, geo["positions_by_pose_m"])]
    body_a, body_b = [native_mesh(name, geo[positions], geo["body_triangles"])
                      for name, positions in (("body_straight", "body_positions_straight_m"),
                                              ("body_bent", "body_positions_bent_m"))]
    s = geo["s"]
    free = geo["free_vertex"]
    lo, hi = data["cut_bounds_s"]
    require(len(s) == len(free) == len(meshes[0].vertices)
            and all(type(f) is bool for f in free)
            and all(math.isfinite(x) and lo - 1e-5 <= x <= hi + 1e-5 for x in s),
            "Invalid trim coordinates or motion mask")
    patch, shortened, compressed, invalid = compare_fields(meshes, data["faces"],
                                                            metres, free, s, geo["uv"],
                                                            data["patch_criterion"])
    require(bool(patch) and len(patch) == data["valid_patch_faces"]
            and shortened == data["kinematic_faces_shorter_than_straight_by_gt_0_001"]
            and compressed == data["kinematic_faces_below_relaxed_by_gt_0_001"],
            "Unpaired or inconsistent face coverage")

    topo = [tangent_audit(mesh, metres) for mesh in meshes]
    contacts = [body_audit(garment, body, patch)
                for garment, body in zip(meshes, (body_a, body_b, body_b))]
    delta = [(v.co - w.co).length * 1000.0 for v, w in zip(meshes[1].vertices, meshes[2].vertices)]
    moved = [d for d, is_free in zip(delta, free) if is_free]
    pinned = [d for d, is_free in zip(delta, free) if not is_free]
    outline = projection_receipts(meshes)
    require(all(map(math.isfinite, delta)) and moved and pinned, "Missing motion controls")
    require(max(pinned) < 0.001, "Bent solve moved a kinematic boundary vertex")
    if frozen:
        require(shortened > 0 and max(moved) > 0.01, "No strain/solver response in frozen fixture")
        require(any(view["straight_vs_bent_solved_xor_samples"] > 0 for view in outline.values()),
                "Straight and bent coverage are identical")
    receipt = {
        "format": "reachin.wrinkle-blender-qc-v1",
        "status": "measured_sample_not_physical_acceptance",
        "blender": bpy.app.version_string,
        "pose_order": POSES,
        "valid_sample_faces": len(patch),
        "undefined_patch_faces": invalid,
        "shorter_than_straight_face_count": shortened,
        "compressed_below_relaxed_face_count": compressed,
        "vertex_count": len(delta),
        "triangle_count": len(geo["triangles"]),
        "style_trim_match_by_pose": data["style_trim_match_by_pose"],
        "trim_s_range": [min(s), max(s)],
        "solver_minus_kinematic_max_free_mm": max(moved),
        "solver_minus_kinematic_rms_free_mm": math.sqrt(sum(x*x for x in moved) / len(moved)),
        "solver_minus_kinematic_max_pinned_mm": max(pinned),
        "normal_offset_and_overlap_sample_by_pose": contacts,
        "native_mesh_audit_by_pose": topo,
        "diagnostic_nonregression_checks": {
            "no_added_geometric_degenerate_faces_at_bend":
                topo[2]["geometrically_degenerate_faces"] <= topo[1]["geometrically_degenerate_faces"],
            "no_added_invalid_tangent_loops_at_bend":
                topo[2]["invalid_checked_tangent_loops"] <= topo[1]["invalid_checked_tangent_loops"],
            "style_trim_matches": all(data["style_trim_match_by_pose"]),
            "no_more_bvh_overlapping_faces_than_bent_kinematic":
                contacts[2]["bvh_overlapping_patch_faces"] <= contacts[1]["bvh_overlapping_patch_faces"],
            "no_more_inward_samples_than_bent_kinematic":
                contacts[2]["inward_samples_over_0_1mm"] <= contacts[1]["inward_samples_over_0_1mm"],
        },
        "orthographic_sample_pitch_mm": SAMPLE_MM,
        "unoccluded_silhouette_coverage": outline,
    }

    # Native face attributes keep the valid field distinct from off-patch zeros.
    for i, mesh in enumerate(meshes):
        mesh.attributes.new("reachin_wrinkle_patch_valid", "BOOLEAN", "FACE")
        mesh.attributes.new("reachin_axial_pose_shortening", "FLOAT", "FACE")
        mesh.attributes.new("reachin_axial_compression_below_relaxed", "FLOAT", "FACE")
        valid = mesh.attributes["reachin_wrinkle_patch_valid"]
        shorten = mesh.attributes["reachin_axial_pose_shortening"]
        comp = mesh.attributes["reachin_axial_compression_below_relaxed"]
        for j in patch:
            valid.data[j].value = True
            if i:
                shorten.data[j].value = data["faces"][j]["axial_pose_shortening"][i-1]
                comp.data[j].value = data["faces"][j]["axial_compression_below_relaxed"][i-1]

    return receipt, [*meshes, body_a, body_b]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("handoff", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--check-frozen", action="store_true")
    parser.add_argument("--save-blend", action="store_true")
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    if args.out.exists():
        raise FileExistsError(f"Output already exists: {args.out}")
    with args.handoff.open(encoding="utf-8") as stream:
        data = json.load(stream)
    receipt, meshes = inspect(data, args.check_frozen)
    args.out.mkdir()
    if args.save_blend and meshes:
        collection = bpy.data.collections.new("ReachinStockings Knee Drive")
        bpy.context.scene.collection.children.link(collection)
        for n, mesh in enumerate(meshes):
            obj = bpy.data.objects.new(mesh.name, mesh)
            collection.objects.link(obj)
            obj.hide_render = n not in (2, 4)
            obj.hide_set(obj.hide_render)
        bpy.ops.wm.save_as_mainfile(filepath=str((args.out / "knee-drive.blend").resolve()))
    with (args.out / "wrinkle-blender-qc-v1.json").open("x", encoding="utf-8") as stream:
        json.dump(receipt, stream, indent=2, allow_nan=False)
        stream.write("\n")
    print("BLENDER_WRINKLE_DRIVE", json.dumps(receipt, allow_nan=False))


if __name__ == "__main__":
    main()
