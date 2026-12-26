"""Optional Blender-native fixed-pose shoe-lining geometry diagnostic.

This is a positional feasibility experiment, NOT a dynamics or pressure solver.
The program never modifies input meshes, recipes, or Reachin engineering exports.
Run in Blender's Python (mathutils BVHTree), not ordinary Python.
"""
import argparse
import hashlib
import json
import math
from dataclasses import dataclass
from pathlib import Path

from mathutils import Vector
from mathutils.bvhtree import BVHTree

DOWN = Vector((0.0, -1.0, 0.0))
MAX_TRAVEL = 0.003
SKIN_RAY_GAP = 0.0002
LINER_RAY_GAP = 0.00025
MIN_VERTEX_TRIANGLE_GAP = 0.0002
STEP = 0.00012
MAX_ITERATIONS = 20
EDGE_RATIO_RANGE = (0.8, 1.2)


class Rejected(Exception):
    """A named geometric constraint was not satisfied."""


@dataclass
class Mesh:
    vertices: list
    faces: list
    side: list | None = None
    longitudinal: list | None = None

    def bvh(self):
        return BVHTree.FromPolygons(self.vertices, self.faces, all_triangles=True)

    def foot_bvh(self, side):
        faces = [
            face
            for face in self.faces
            if all(self.side[i] == side and self.longitudinal[i] < 0.145 for i in face)
        ]
        if not faces:
            raise Rejected("no foot triangle support")
        return BVHTree.FromPolygons(self.vertices, faces, all_triangles=True)


def digest(path):
    if not path.is_file() or path.stat().st_size > 32 * 1024 * 1024:
        raise ValueError("diagnostic input must be a regular file smaller than 32 MiB")
    sha = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(65536), b""):
            sha.update(chunk)
    return sha.hexdigest()


def read_mesh(path, metadata):
    if path.stat().st_size > 32 * 1024 * 1024:
        raise ValueError("diagnostic OBJ must be smaller than 32 MiB")
    vertices, faces, side, longitudinal = [], [], [], []
    for line in path.read_text(encoding="utf-8").splitlines():
        words = line.split()
        if not words or line.lstrip().startswith("#"):
            continue
        if words[0] == "v" and len(words) == 4:
            p = Vector(tuple(map(float, words[1:])))
            if not all(math.isfinite(c) and abs(c) < 3 for c in p):
                raise ValueError("invalid metre-space vertex")
            vertices.append(p)
        elif words[0] == "vt" and metadata and len(words) == 3:
            k, s = int(words[1]), float(words[2])
            if k not in (0, 1) or not math.isfinite(s) or not 0 <= s <= 1:
                raise ValueError("invalid foot metadata")
            side.append(k)
            longitudinal.append(s)
        elif words[0] == "f" and len(words) == 4:
            faces.append(tuple(int(i) - 1 for i in words[1:]))
        else:
            raise ValueError("expected diagnostic position-only triangle OBJ")
    if (
        not vertices
        or not faces
        or len(vertices) > 100000
        or len(faces) > 200000
        or any(min(f) < 0 or max(f) >= len(vertices) or len(set(f)) != 3 for f in faces)
        or (metadata and len(side) != len(vertices))
    ):
        raise ValueError("invalid diagnostic mesh topology or metadata")
    return Mesh(vertices, faces, side if metadata else None, longitudinal if metadata else None)


def write_mesh(path, mesh):
    with path.open("x", encoding="utf-8") as file:
        file.write("# Foot-local metre-space diagnostic geometry, not an engineering asset.\n")
        for p in mesh.vertices:
            file.write(f"v {p.x:.9f} {p.y:.9f} {p.z:.9f}\n")
        if mesh.side is not None:
            for side, s in zip(mesh.side, mesh.longitudinal):
                file.write(f"vt {side} {s:.9f}\n")
        for face in mesh.faces:
            file.write("f " + " ".join(str(i + 1) for i in face) + "\n")


def top(surface, x, z):
    p, _, index, _ = surface.ray_cast(Vector((x, 0.4, z)), DOWN, 0.8)
    return p.y if index is not None else None


def validate_bounds(bounds):
    if (
        len(bounds) != 4
        or not all(isinstance(x, (int, float)) and math.isfinite(x) and abs(x) < 0.5 for x in bounds)
    ):
        raise ValueError("expected four finite foot-local bounds in metres")
    x0, x1, z0, z1 = bounds
    if not (0.005 <= x1 - x0 <= 0.15 and 0.005 <= z1 - z0 <= 0.15):
        raise ValueError("local rectangle dimensions must be 5–150 mm")
    return tuple(bounds)


def nominal_last(body, stocking, bounds, interference):
    """Author a custom local inner panel from the actual garment envelope.

    This is intentionally a nominal custom-last *design*. It is not a measured
    retail shoe, and the requested interference does not represent a pressure.
    """
    x0, x1, z0, z1 = bounds
    if not (isinstance(interference, (int, float)) and 0.0001 <= interference <= 0.0015):
        raise ValueError("authored nominal interference must be 0.1–1.5 mm")
    vertices, faces = [], []
    grid = 12
    for j in range(grid + 1):
        for i in range(grid + 1):
            u, t = i / grid, j / grid
            x, z = x0 + (x1 - x0) * u, z0 + (z1 - z0) * t
            h, g = top(body, x, z), top(stocking, x, z)
            if h is None or g is None:
                raise Rejected("nominal panel lacks actual ray support")
            weight = min(min(u, 1 - u, t, 1 - t) / 0.25, 1.0)
            weight = weight * weight * (3 - 2 * weight)
            flare = (1 - weight) * 0.0015
            vertices.append(Vector((x, max(h + 0.0006, g + flare - interference * weight), z)))
    for j in range(grid):
        for i in range(grid):
            a = j * (grid + 1) + i
            b, c = a + 1, a + grid + 1
            d = c + 1
            faces.extend(((a, b, d), (a, d, c)))
    return Mesh(vertices, faces)


def validate_liner_winding(liner):
    for a, b, c in liner.faces:
        p, q, r = [liner.vertices[i] for i in (a, b, c)]
        if (q - p).cross(r - p).y >= -1e-10:
            raise Rejected("liner must be a nondegenerate inward/downward-facing local panel")


def face_ids(overlap):
    return {i for i, _ in overlap}


def validate_moved_region(stocking, side, changed):
    if any(stocking.side[i] != side or stocking.longitudinal[i] > 0.14 for i in changed):
        raise Rejected("seam-preserving move extends outside selected foot region")


def validate_final_vertical_clearance(skin_gaps, liner_gaps):
    # Check each affected vertex after seam propagation and face projection.
    # Nearest BVH distances are unsigned; a buried copy could still be far
    # from the body surface without crossing a triangle.
    if not skin_gaps or min(skin_gaps) < SKIN_RAY_GAP - 1e-6:
        raise Rejected("final vertical skin clearance")
    if not liner_gaps or min(liner_gaps) < LINER_RAY_GAP - 1e-6:
        raise Rejected("final vertical liner clearance")


def fit(body, stocking, side, bounds, interference=None, explicit_liner=None):
    """Bounded vertical point+face projection with fail-closed geometry gates."""
    body_full, cloth_full = body.bvh(), stocking.bvh()
    body_foot, cloth_foot = body.foot_bvh(side), stocking.foot_bvh(side)
    liner = (
        explicit_liner
        if explicit_liner is not None
        else nominal_last(body_foot, cloth_foot, bounds, interference)
    )
    validate_liner_winding(liner)
    lining = liner.bvh()
    if lining.overlap(body_full):
        raise Rejected("liner intersects posed body")
    before = cloth_full.overlap(lining)
    if not before:
        raise Rejected("no liner-stocking contact to resolve")
    original_body_hits = face_ids(cloth_full.overlap(body_full))
    original = stocking.vertices
    fitted = [p.copy() for p in original]
    changed = set()
    x0, x1, z0, z1 = bounds
    for i, p in enumerate(original):
        if (
            stocking.side[i] != side
            or stocking.longitudinal[i] > 0.14
            or not (x0 <= p.x <= x1 and z0 <= p.z <= z1)
        ):
            continue
        lo, hi, garment_top = (top(s, p.x, p.z) for s in (body_foot, lining, cloth_foot))
        if None in (lo, hi, garment_top) or abs(garment_top - p.y) > 0.00018:
            continue
        target = hi - LINER_RAY_GAP
        if p.y <= target:
            continue
        if target - lo < SKIN_RAY_GAP or p.y - target > MAX_TRAVEL:
            raise Rejected("vertex skin clearance or travel limit")
        fitted[i].y = target
        changed.add(i)
    if len(changed) < 5:
        raise Rejected("fewer than five affected upper vertices")

    # Preserve duplicate seam positions; the key uses the encoded input precision.
    def seam_key(p):
        return tuple(round(q, 7) for q in p)
    groups = {}
    for i, p in enumerate(original):
        groups.setdefault(seam_key(p), []).append(i)
    offsets = {}
    for i in sorted(changed):
        key = seam_key(original[i])
        delta = fitted[i].y - original[i].y
        offsets[key] = min(delta, offsets.get(key, 0.0))
    for key, delta in offsets.items():
        for i in groups[key]:
            fitted[i].y = original[i].y + delta
            changed.add(i)
    validate_moved_region(stocking, side, changed)

    # Resolve remaining actual triangle contacts, not only the sampled vertices.
    projection_iterations = 0
    surface = Mesh(fitted, stocking.faces).bvh()
    for _ in range(MAX_ITERATIONS):
        hits = surface.overlap(lining)
        if not hits:
            break
        projection_iterations += 1
        vertices = {v for f, _ in hits for v in stocking.faces[f]}
        vertices = {i for v in vertices for i in groups[seam_key(original[v])]}
        for i in sorted(vertices):
            p = original[i]
            lo, garment_top = top(body_foot, p.x, p.z), top(cloth_foot, p.x, p.z)
            if (
                stocking.side[i] != side
                or stocking.longitudinal[i] > 0.14
                or lo is None
                or garment_top is None
                or abs(garment_top - p.y) > 0.0003
            ):
                raise Rejected("face contact outside supported upper-foot region")
            target = fitted[i].y - STEP
            if target - lo < SKIN_RAY_GAP or p.y - target > MAX_TRAVEL:
                raise Rejected("face projection skin clearance or travel limit")
            fitted[i].y = target
            changed.add(i)
        surface = Mesh(fitted, stocking.faces).bvh()
    if surface.overlap(lining):
        raise Rejected("residual face contact")
    validate_moved_region(stocking, side, changed)

    affected = {i for i, face in enumerate(stocking.faces) if set(face) & changed}
    actual_body_hits = face_ids(surface.overlap(body_full))
    if actual_body_hits - original_body_hits or actual_body_hits & affected:
        raise Rejected("new or affected stocking face intersects body")
    inward_travels = [original[i].y - fitted[i].y for i in changed]
    if min(inward_travels) < 0 or max(inward_travels) > MAX_TRAVEL:
        raise Rejected("final seam-preserving travel bound")
    nearest_skin = min(body_full.find_nearest(fitted[i])[3] for i in changed)
    nearest_liner = min(lining.find_nearest(fitted[i])[3] for i in changed)
    if min(nearest_skin, nearest_liner) < MIN_VERTEX_TRIANGLE_GAP:
        raise Rejected("nearest affected vertex-to-triangle clearance below 0.2 mm")

    skin_gaps, liner_gaps, edge_ratios = [], [], []
    for i in changed:
        p = fitted[i]
        s = top(body_foot, p.x, p.z)
        if s is None:
            raise Rejected("final skin ray unsupported")
        skin_gaps.append(p.y - s)
        h = top(lining, p.x, p.z)
        if h is not None:
            liner_gaps.append(h - p.y)
    validate_final_vertical_clearance(skin_gaps, liner_gaps)
    for i in affected:
        a, b, c = stocking.faces[i]
        p, q, r = original[a], original[b], original[c]
        x, y, z = fitted[a], fitted[b], fitted[c]
        n0, n1 = (q - p).cross(r - p), (y - x).cross(z - x)
        if n1.length_squared < 1e-16 or n0.dot(n1) <= 0:
            raise Rejected("degenerated or reversed affected face")
        for j, k in ((a, b), (b, c), (c, a)):
            old = (original[j] - original[k]).length
            if old > 1e-6:
                edge_ratios.append((fitted[j] - fitted[k]).length / old)
    if min(edge_ratios) < EDGE_RATIO_RANGE[0] or max(edge_ratios) > EDGE_RATIO_RANGE[1]:
        raise Rejected("affected edge length outside bounded diagnostic range")
    result = {
        "affected_vertices": len(changed),
        "affected_triangles": len(affected),
        "liner_contact_triangles_before": len(face_ids(before)),
        "liner_contact_triangles_after": 0,
        "new_body_intersections": 0,
        "affected_body_intersections": 0,
        "max_inward_travel_mm": max(inward_travels) * 1000,
        "face_projection_iterations": projection_iterations,
        "minimum_vertical_skin_gap_mm": min(skin_gaps) * 1000,
        "minimum_vertical_liner_gap_mm": min(liner_gaps) * 1000,
        "minimum_vertex_to_body_triangle_mm": nearest_skin * 1000,
        "minimum_vertex_to_liner_triangle_mm": nearest_liner * 1000,
        "edge_length_ratio_range": [min(edge_ratios), max(edge_ratios)],
        "displacements": [
            {"vertex_index": i, "local_y_delta_m": fitted[i].y - original[i].y}
            for i in sorted(changed)
        ],
    }
    return result, Mesh(fitted, stocking.faces, stocking.side, stocking.longitudinal), liner


def validate_case_provenance(case):
    fields = {
        "schema", "case", "side", "mannequin", "pose", "cut_type",
        "body_source", "fit_basis", "authored_thigh_squish", "effective_thigh_squish",
        "units", "coordinates", "vertex_metadata",
    }
    if (
        not isinstance(case, dict)
        or set(case) != fields
        or case.get("schema") != 2
        or not isinstance(case.get("case"), str)
        or not case["case"]
        or case.get("units") != "metres"
        or case.get("coordinates") != "posed_foot_local_xyz"
        or case.get("vertex_metadata") != "vt_side_s_not_uv"
        or case.get("side") not in ("L", "R")
        or case.get("pose") not in ("HighHeel", "SeatedCrossed")
        or case.get("body_source") != "bundled_cc0"
        or case.get("mannequin") not in REFERENCE_BODIES.values()
        or case.get("cut_type") not in ("Ankle", "KneeHigh", "OverKnee", "ThighHigh", "Pantyhose")
        or case.get("fit_basis") not in ("preview_shape", "target_neutral")
    ):
        raise ValueError("expected schema-2 named static bundled foot-local QA input")
    authored = case["authored_thigh_squish"]
    effective = case["effective_thigh_squish"]
    if not all(type(v) in (int, float) and math.isfinite(v) for v in (authored, effective)):
        raise ValueError("expected finite authored/effective fit control")
    expected = 0.0 if case["fit_basis"] == "target_neutral" else min(1.0, max(0.0, authored))
    if effective != expected:
        raise ValueError("effective fit control differs from requested fit basis")


def read_case(directory):
    path = directory / "case.json"
    if not path.is_file() or path.stat().st_size > 65536:
        raise ValueError("expected bounded schema-2 case metadata")
    source = path.read_bytes()
    if len(source) > 65536:
        raise ValueError("case metadata exceeds 64 KiB")
    case = json.loads(source.decode("utf-8"))
    validate_case_provenance(case)
    hashes = {"case.json": hashlib.sha256(source).hexdigest()}
    hashes.update({name: digest(directory / name) for name in ("body.obj", "stocking.obj")})
    return case, hashes

def execute_case(directory, spec, out, explicit_liner_path=None):
    case, hashes = read_case(directory)
    if spec.get("schema") != 1 or spec.get("input_sha256") != hashes:
        raise ValueError("spec must bind the exact input mesh SHA-256 values")
    bounds = validate_bounds(spec["panel_bounds_m"])
    mode = spec["mode"]
    extra = {
        "nominal_custom_last": "authored_interference_m",
        "provided_liner": "liner_sha256",
    }.get(mode)
    if extra is None or set(spec) != {"schema", "mode", "input_sha256", "panel_bounds_m", extra}:
        raise ValueError("unknown liner input mode or unexpected specification fields")
    body = read_mesh(directory / "body.obj", True)
    garment = read_mesh(directory / "stocking.obj", True)
    liner = None
    if mode == "provided_liner":
        if explicit_liner_path is None or spec.get("liner_sha256") != digest(explicit_liner_path):
            raise ValueError("explicit liner must be named and match the supplied SHA-256")
        liner = read_mesh(explicit_liner_path, False)
    elif explicit_liner_path is not None:
        raise ValueError("--liner requires the provided_liner spec mode")
    report = {
        "schema": 1,
        "case": case,
        "input_sha256": hashes,
        "spec": spec,
        "limitation": "Static nominal geometry only; not physical forces, validated material strain, cloth self-collision, or a retail shoe. Neighboring triangles may move beyond the initial panel footprint.",
        "constraints_m": {
            "max_inward_travel": MAX_TRAVEL,
            "skin_ray_gap": SKIN_RAY_GAP,
            "liner_ray_gap": LINER_RAY_GAP,
            "min_affected_vertex_triangle_gap": MIN_VERTEX_TRIANGLE_GAP,
            "step": STEP,
        },
        "max_iterations": MAX_ITERATIONS,
    }
    out.mkdir()
    try:
        result, candidate, inner = fit(
            body, garment, int(case["side"] == "L"), bounds,
            spec.get("authored_interference_m"), liner,
        )
        report.update(status="accepted", metrics=result)
        write_mesh(out / "candidate_stocking.obj", candidate)
        write_mesh(out / "inner_last.obj", inner)
    except Rejected as error:
        report.update(status="rejected", reason=str(error))
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(case["case"], report["status"], report.get("reason", ""), flush=True)
    return report


REFERENCE_BODIES = {
    "standard": "builtin_cc0_female_lower",
    "generic": "builtin_cc0_female_generic_lower",
    "athletic": "builtin_cc0_female_athletic_lower",
}
REFERENCE_POSES = {"heel": "HighHeel", "seated": "SeatedCrossed"}
REFERENCE_CASES = {
    f"{body}-{pose}-{side}": {
        "mannequin": mannequin, "pose": preset, "side": side,
    }
    for body, mannequin in REFERENCE_BODIES.items()
    for pose, preset in REFERENCE_POSES.items()
    for side in ("L", "R")
}


def validate_reference_case(name, case):
    expected = {
        "case": name, **REFERENCE_CASES[name],
        "cut_type": "Pantyhose", "body_source": "bundled_cc0",
        "fit_basis": "preview_shape",
        "authored_thigh_squish": 0.0, "effective_thigh_squish": 0.0,
    }
    if any(case.get(key) != value for key, value in expected.items()):
        raise ValueError("fixture label, body, pose, side, cut or fit basis differs from native input")


def replay_reference(root, fixtures, out):
    data = json.loads(fixtures.read_text())
    expected = set(REFERENCE_CASES)
    if data.get("schema") != 1 or set(data.get("cases", {})) != expected:
        raise ValueError("expected explicit v1 twelve-case fixture manifest")
    out.mkdir()
    reports = []
    for name, fixture in sorted(data["cases"].items()):
        if "/" in name or "\\" in name or name in (".", ".."):
            raise ValueError("invalid case label")
        source = root / name
        case, hashes = read_case(source)
        validate_reference_case(name, case)
        if set(fixture) != {"panel_bounds_m", "authored_interference_m"}:
            raise ValueError("unexpected reference fixture fields")
        spec = {
            "schema": 1,
            "mode": "nominal_custom_last",
            "input_sha256": hashes,
            **fixture,
        }
        reports.append(execute_case(source, spec, out / name))
        if read_case(source)[1] != hashes:
            raise RuntimeError(f"reference input {name} was modified")
    if not all(r["status"] == "accepted" for r in reports):
        raise RuntimeError("reference replay rejected one or more named cases")

    # Independent controls: replay an explicitly provided inner mesh (not a
    # regenerated nominal shape), a too-loose liner, invalid winding, and a
    # region with no ray support. These are diagnostics, not solver inputs.
    first = reports[0]
    name = first["case"]["case"]
    source, source_out = root / name, out / name
    case, hashes = read_case(source)
    liner = source_out / "inner_last.obj"
    explicit_spec = {
        "schema": 1,
        "mode": "provided_liner",
        "input_sha256": hashes,
        "panel_bounds_m": first["spec"]["panel_bounds_m"],
        "liner_sha256": digest(liner),
    }
    repeat = execute_case(source, explicit_spec, out / "control_explicit", liner)
    if repeat["status"] != "accepted":
        raise RuntimeError("explicit inner-liner replay failed")
    controls = [
        ("loose", lambda m: Mesh([p + Vector((0, 0.04, 0)) for p in m.vertices], m.faces),
         "no liner-stocking contact to resolve"),
        ("tight", lambda m: Mesh([p - Vector((0, 0.005, 0)) for p in m.vertices], m.faces),
         "liner intersects posed body"),
        ("reversed", lambda m: Mesh(m.vertices, [(a, c, b) for a, b, c in m.faces]),
         "liner must be a nondegenerate inward/downward-facing local panel"),
    ]
    def require_rejection(report, directory, reason):
        if report["status"] != "rejected" or report.get("reason") != reason:
            raise RuntimeError(f"negative control {directory.name} did not reject for the intended constraint")
        if any((directory / filename).exists() for filename in ("candidate_stocking.obj", "inner_last.obj")):
            raise RuntimeError(f"negative control {directory.name} published candidate geometry")

    for key, change, reason in controls:
        altered = change(read_mesh(liner, False))
        path = out / f"control_{key}.obj"
        write_mesh(path, altered)
        bad_spec = {**explicit_spec, "liner_sha256": digest(path)}
        directory = out / f"control_{key}"
        report = execute_case(source, bad_spec, directory, path)
        require_rejection(report, directory, reason)
    bad_spec = {**first["spec"], "panel_bounds_m": [0.4, 0.43, 0.4, 0.44]}
    directory = out / "control_no_support"
    report = execute_case(source, bad_spec, directory)
    require_rejection(report, directory, "nominal panel lacks actual ray support")
    # A spec must never accidentally apply to a changed input mesh.
    wrong_hash = {**explicit_spec, "input_sha256": {**hashes, "stocking.obj": "0" * 64}}
    try:
        execute_case(source, wrong_hash, out / "control_wrong_hash", liner)
    except ValueError:
        pass
    else:
        raise RuntimeError("mismatched input hash was accepted")
    if (out / "control_wrong_hash").exists():
        raise RuntimeError("mismatched input hash created an output directory")
    # The canonical label must bind the actual declared body/pose/side.
    # Exercise every field, not merely the directory-name match.
    altered_labels = {
        "case": "standard-seated-R", "mannequin": REFERENCE_BODIES["standard"],
        "pose": "SeatedCrossed", "side": "R",
    }
    for field, value in altered_labels.items():
        try:
            validate_reference_case(name, {**case, field: value})
        except ValueError:
            pass
        else:
            raise RuntimeError(f"mismatched reference {field} was accepted")

    # Inject conflicting metadata on a coincident seam copy of an actual
    # moved cloth vertex. Keep faces unchanged so ray support is unaffected.
    # The guards must refuse both another foot and an out-of-region copy.
    body_mesh = read_mesh(source / "body.obj", True)
    cloth_mesh = read_mesh(source / "stocking.obj", True)
    inner_mesh = read_mesh(liner, False)
    foot_side = int(case["side"] == "L")
    body_foot = body_mesh.foot_bvh(foot_side)
    cloth_foot = cloth_mesh.foot_bvh(foot_side)
    lining = inner_mesh.bvh()
    x0, x1, z0, z1 = explicit_spec["panel_bounds_m"]
    seam_probe = None
    for displacement in repeat["metrics"]["displacements"]:
        i = displacement["vertex_index"]
        p = cloth_mesh.vertices[i]
        if not (x0 <= p.x <= x1 and z0 <= p.z <= z1):
            continue
        lo, hi, garment_top = (top(surface, p.x, p.z) for surface in (body_foot, lining, cloth_foot))
        if None not in (lo, hi, garment_top) and abs(garment_top - p.y) <= 0.00018 and p.y > hi - LINER_RAY_GAP:
            seam_probe = i
            break
    if seam_probe is None:
        raise RuntimeError("seam-region negative control has no initially contacting vertex")
    for invalid_side, invalid_s in (
        (1 - foot_side, cloth_mesh.longitudinal[seam_probe]), (foot_side, 0.15),
    ):
        conflicting = Mesh(
            cloth_mesh.vertices + [cloth_mesh.vertices[seam_probe].copy()], cloth_mesh.faces,
            cloth_mesh.side + [invalid_side], cloth_mesh.longitudinal + [invalid_s],
        )
        try:
            fit(body_mesh, conflicting, foot_side, explicit_spec["panel_bounds_m"], explicit_liner=inner_mesh)
        except Rejected as error:
            if str(error) != "seam-preserving move extends outside selected foot region":
                raise RuntimeError("negative seam control rejected for the wrong constraint") from error
        else:
            raise RuntimeError("seam move escaped the selected foot region")
    # Isolate the final signed gate using one accepted replay's reported
    # vertical minima, then deliberately supply an insufficient positive gap
    # and a buried position whose unsigned distance alone could look safe.
    replay_skin = repeat["metrics"]["minimum_vertical_skin_gap_mm"] / 1000
    replay_liner = repeat["metrics"]["minimum_vertical_liner_gap_mm"] / 1000
    validate_final_vertical_clearance([replay_skin], [replay_liner])
    for wrong_skin_gap in (SKIN_RAY_GAP * 0.5, -0.0005):
        try:
            validate_final_vertical_clearance([wrong_skin_gap], [replay_liner])
        except Rejected as error:
            if str(error) != "final vertical skin clearance":
                raise RuntimeError("signed skin-gap control rejected for the wrong constraint") from error
        else:
            raise RuntimeError("insufficient or buried skin-gap control was accepted")
    if read_case(source)[1] != hashes:
        raise RuntimeError("explicit and rejected controls modified the input")
    metrics = [r["metrics"] for r in reports]
    summary = {
        "schema": 1,
        "status": "pass",
        "named_cases": len(reports),
        "max_inward_travel_mm_range": [
            min(m["max_inward_travel_mm"] for m in metrics),
            max(m["max_inward_travel_mm"] for m in metrics),
        ],
        "minimum_vertical_skin_gap_mm": min(m["minimum_vertical_skin_gap_mm"] for m in metrics),
        "minimum_vertical_liner_gap_mm": min(m["minimum_vertical_liner_gap_mm"] for m in metrics),
        "minimum_changed_vertex_body_distance_mm": min(m["minimum_vertex_to_body_triangle_mm"] for m in metrics),
        "minimum_changed_vertex_liner_distance_mm": min(m["minimum_vertex_to_liner_triangle_mm"] for m in metrics),
        "liner_contact_triangles_after": sum(m["liner_contact_triangles_after"] for m in metrics),
        "new_body_intersections": sum(m["new_body_intersections"] for m in metrics),
        "affected_body_intersections": sum(m["affected_body_intersections"] for m in metrics),
        "explicit_liner_replay": "accepted",
        "rejected_input_controls": len(controls) + 2,
        "rejected_label_controls": len(altered_labels),
        "unchanged_reference_inputs": len(reports),
        "rejected_geometry_dirs_without_candidate": len(controls) + 1,
        "wrong_hash_preflight_without_output": True,
        "rejected_seam_controls": 2,
        "rejected_signed_skin_gap_controls": 2,
        "limitation": "Observed fixed-pose geometric feasibility only; no measured pressure or validated physical fit.",
    }
    (out / "reference_summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print("SHOE_REFERENCE_PASS", json.dumps(summary, sort_keys=True), flush=True)
    print("12/12 named real cases and 6 explicit controls passed; 4 label and 2 seam-region controls passed", flush=True)


def verify_fit_basis(root, out):
    """Compare actual generated full-mesh bytes, not just metadata declarations."""
    expected = {
        "preview-zero": ("preview_shape", 0.0, 0.0),
        "preview-authored": ("preview_shape", 0.65, 0.65),
        "target-neutral": ("target_neutral", 0.65, 0.0),
    }
    cases = {}
    for name, (basis, authored, effective) in expected.items():
        case, hashes = read_case(root / name)
        values = {
            "case": name, "side": "L", "mannequin": REFERENCE_BODIES["standard"],
            "pose": "HighHeel", "cut_type": "ThighHigh", "body_source": "bundled_cc0",
            "fit_basis": basis, "authored_thigh_squish": authored, "effective_thigh_squish": effective,
        }
        if any(case.get(key) != value for key, value in values.items()):
            raise RuntimeError(f"fit basis probe {name} has inconsistent native metadata")
        cases[name] = {"case": case, "input_sha256": hashes}

    baseline = cases["preview-zero"]["input_sha256"]
    preview = cases["preview-authored"]["input_sha256"]
    neutral = cases["target-neutral"]["input_sha256"]
    for filename in ("body.obj", "stocking.obj"):
        if neutral[filename] != baseline[filename] or preview[filename] == baseline[filename]:
            raise RuntimeError(f"{filename} did not respond correctly to the actual fit basis")

    # Verify that old or inconsistent provenance cannot be used for a fit.
    # Exercise the same validator used by every input, not a second parser.
    source = cases["preview-authored"]["case"]
    corruptions = {
        "old_schema": {"schema": 1},
        "external_body": {"body_source": "external_mesh"},
        "different_basis": {"fit_basis": "target_neutral"},
        "different_effective": {"effective_thigh_squish": 0.0},
        "invalid_authored": {"authored_thigh_squish": "unknown"},
    }
    for name, alteration in corruptions.items():
        try:
            validate_case_provenance({**source, **alteration})
        except ValueError:
            pass
        else:
            raise RuntimeError(f"inconsistent fit provenance {name} was accepted")
    report = {
        "schema": 1,
        "status": "pass",
        "limitation": "Full posed-mesh hash comparison of the selected analytical geometry basis; not material compression, pressure, or fit validation.",
        "cases": cases,
        "neutral_equals_preview_zero": ["body.obj", "stocking.obj"],
        "authored_preview_differs_from_preview_zero": ["body.obj", "stocking.obj"],
        "rejected_provenance_controls": sorted(corruptions),
    }
    (out / "fit_basis_report.json").write_text(json.dumps(report, indent=2) + "\n")
    print("FIT_BASIS_PASS", json.dumps({
        "neutral_equals_preview_zero": {
            filename: neutral[filename] for filename in ("body.obj", "stocking.obj")
        },
        "authored_preview": {
            filename: preview[filename] for filename in ("body.obj", "stocking.obj")
        },
        "rejected_provenance_controls": len(corruptions),
    }, sort_keys=True), flush=True)


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--input", type=Path)
    group.add_argument("--reference-root", type=Path)
    group.add_argument("--hash-input", type=Path)
    parser.add_argument("--spec", type=Path)
    parser.add_argument("--fixtures", type=Path)
    parser.add_argument("--fit-basis-root", type=Path, help="optional native three-case fit-basis probe with reference replay")
    parser.add_argument("--liner", type=Path)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args(argv)
    if args.fit_basis_root and not args.reference_root:
        parser.error("--fit-basis-root requires --reference-root")
    if args.hash_input:
        case, hashes = read_case(args.hash_input)
        print(json.dumps({"case": case, "input_sha256": hashes}, indent=2))
        return
    if args.out is None:
        parser.error("--out must be a fresh directory")
    if args.reference_root:
        if args.fixtures is None or args.spec or args.liner:
            parser.error("reference replay requires --fixtures, not --spec or --liner")
        replay_reference(args.reference_root, args.fixtures, args.out)
        if args.fit_basis_root:
            verify_fit_basis(args.fit_basis_root, args.out)
        return
    if args.spec is None or args.fixtures:
        parser.error("single input requires --spec, not --fixtures")
    spec = json.loads(args.spec.read_text())
    report = execute_case(args.input, spec, args.out, args.liner)
    if report["status"] != "accepted":
        raise RuntimeError("nominal fit rejected; see report.json")


if __name__ == "__main__":
    import sys

    main(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else [])
