"""Synthetic geometry controls for #118A/#118B; no material or calibration claims."""
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

from toe_gap_diagnostic import (
    Mesh,
    Surface,
    add,
    dot,
    norm2,
    scale,
    sub,
    analyze,
    area_samples,
    obj,
    point_triangle2,
    sha,
    write_contour_svgs,
)
from toe_gap_paired import compare_support, run_paired
from toe_gap_suite import discover_plan, run_suite, validate_case_config


def box(lo, hi):
    x, y, z = lo
    X, Y, Z = hi
    return Mesh(
        ((x, y, z), (X, y, z), (X, Y, z), (x, Y, z),
         (x, y, Z), (X, y, Z), (X, Y, Z), (x, Y, Z)),
        ((0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7),
         (0, 1, 5), (0, 5, 4), (3, 7, 6), (3, 6, 2),
         (0, 4, 7), (0, 7, 3), (1, 2, 6), (1, 6, 5)),
    )


BODY = box((-.04, 0., 0.), (.04, .032, .08))
NORMAL = box((-.042, -.002, -.002), (.042, .034, .082))
REGION = {"schema": 1, "units": "m", "regions": [
    {"name": "front", "min": [-1, -1, -1], "max": [1, 1, 1]}
]}


def measurements(sock, body=BODY, config=REGION):
    return analyze(body, sock, config, samples=160, near_mm=4.)


def merge(*meshes):
    vertices, faces = [], []
    for mesh in meshes:
        faces.extend(tuple(i + len(vertices) for i in f) for f in mesh.faces)
        vertices.extend(mesh.vertices)
    return Mesh(tuple(vertices), tuple(faces))


def sagging_bridge():
    """Closed continuous envelope with a deep central dorsal notch."""
    stations = ((-.042, .034), (-.013, .034), (0., .013), (.013, .034), (.042, .034))
    vertices = tuple(p for x, y in stations for p in (
        (x, -.002, -.002), (x, y, -.002), (x, -.002, .082), (x, y, .082)
    ))
    faces = []

    def quad(a, b, c, d):
        faces.extend(((a, b, c), (a, c, d)))

    for i in range(0, len(vertices) - 4, 4):
        j = i + 4
        quad(i, i + 1, j + 1, j)
        quad(i + 2, j + 2, j + 3, i + 3)
        quad(i + 1, i + 3, j + 3, j + 1)
        quad(i, j, j + 2, i + 2)
    quad(0, 2, 3, 1)
    i = len(vertices) - 4
    quad(i, i + 1, i + 3, i + 2)
    return Mesh(vertices, tuple(faces))


def serialize(mesh):
    return ("".join("v {} {} {}\n".format(*v) for v in mesh.vertices)
            + "".join("f {} {} {}\n".format(*(i + 1 for i in t)) for t in mesh.faces)).encode()


class ToeGapTests(unittest.TestCase):
    def test_point_to_triangle_face_edge_corner(self):
        tri = ((0., 0., 0.), (1., 0., 0.), (0., 1., 0.))
        self.assertAlmostEqual(point_triangle2((.2, .3, .5), tri), .25)
        self.assertAlmostEqual(point_triangle2((.8, .8, .2), tri), .22)
        self.assertAlmostEqual(point_triangle2((-.3, -.4, 0.), tri), .25)

    def test_area_strata_not_face_count_weighted(self):
        m = Mesh(((0., 0., 0.), (4., 0., 0.), (0., 2., 0.),
                  (10., 0., 0.), (12., 0., 0.), (10., 1., 0.)), ((0, 1, 2), (3, 4, 5)))
        points = list(area_samples(Surface(m), [0, 1], 100))
        self.assertEqual(sum(x > 9 for x, _, _ in points), 20)

    def test_inflated_clearance_different_from_normal(self):
        intended = measurements(NORMAL)["regions"]["front"]
        inflated = measurements(box((-.055, -.015, -.015), (.055, .047, .095)))["regions"]["front"]
        for lane in ("stocking_to_body", "body_to_stocking"):
            self.assertGreater(inflated[lane]["unsigned_distance_mm"]["p50"],
                               intended[lane]["unsigned_distance_mm"]["p50"] + 10.)
        self.assertLess(inflated["stocking_to_body"]["sample_near_fraction_unsigned"], .01)
        self.assertGreater(intended["stocking_to_body"]["sample_near_fraction_unsigned"], .95)

    def test_buried_no_surface_crossing_is_inside(self):
        row = measurements(box((-.034, .006, .006), (.034, .026, .074)))["regions"]["front"]
        forward = row["stocking_to_body"]
        self.assertEqual(forward["sign_class_counts"], {"inside": 160})
        self.assertLess(forward["signed_known_distance_mm"]["max"], -5.)
        self.assertGreater(forward["unsigned_distance_mm"]["min"], 5.)
        self.assertEqual(row["body_to_stocking"]["sign_class_counts"], {"outside": 160})

    def test_open_reverse_remains_unsigned_and_exact_seam_copies_weld(self):
        result = measurements(Mesh(NORMAL.vertices, NORMAL.faces[:-2]))
        self.assertGreater(result["topology"]["stocking"]["boundary_edges"], 0)
        row = result["regions"]["front"]
        self.assertIsNone(row["body_to_stocking"]["signed_known_distance_mm"])
        self.assertEqual(row["body_to_stocking"]["sign_class_counts"], {"unknown_topology": 160})
        self.assertEqual(row["stocking_to_body"]["sign_class_counts"], {"outside": 160})
        # Each face has private vertex IDs, like duplicated render seams.
        vertices = tuple(p for t in NORMAL.faces for p in NORMAL.triangle(t))
        seam_mesh = Mesh(vertices, tuple((i, i + 1, i + 2) for i in range(0, len(vertices), 3)))
        audit = Surface(seam_mesh).audit
        self.assertEqual(audit["exact_position_seam_copies"], 28)
        self.assertTrue(audit["parity_eligible_topology"])

    def test_toe_gap_collapse_detected_by_authored_section_probe(self):
        toe_body = merge(box((-.04, 0., 0.), (-.01, .032, .08)),
                         box((.01, 0., 0.), (.04, .032, .08)))
        collapsed = sagging_bridge()
        self.assertTrue(Surface(collapsed).audit["parity_eligible_topology"])
        config = {**REGION, "dorsal_probes": [
            {"name": "authored_intertoe_gap", "x_m": 0., "z_m": .05},
            {"name": "left_control", "x_m": -.02, "z_m": .05},
        ]}
        before = measurements(NORMAL, toe_body, config)["dorsal_probes"]
        after = measurements(collapsed, toe_body, config)["dorsal_probes"]
        self.assertIsNone(before["authored_intertoe_gap"]["body_y_mm"])
        self.assertEqual(before["authored_intertoe_gap"]["stocking_y_mm"], 34.)
        self.assertAlmostEqual(after["authored_intertoe_gap"]["stocking_y_mm"], 13.)
        self.assertEqual(before["left_control"], after["left_control"])

    def test_missing_region_not_zero_distances(self):
        config = {**REGION, "regions": [
            {"name": "none", "min": [.5, .5, .5], "max": [1., 1., 1.]}
        ]}
        row = measurements(NORMAL, config=config)["regions"]["none"]
        self.assertIsNone(row["legacy_unweighted_stocking_face_centroids_mm"])
        self.assertIsNone(row["stocking_to_body"]["unsigned_distance_mm"])
        self.assertIsNone(row["stocking_to_body"]["sample_near_fraction_unsigned"])

    def test_strict_input_and_exclusive_report_cli(self):
        for malformed in (b"v 0 0 nan\nv 0 0 1\nv 1 0 1\nf 1 2 3\n",
                          b"v 0 0 0\nv 0 0 1\nv 1 0 1\nf 0 2 3\n"):
            with self.assertRaises(ValueError):
                obj(malformed)
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            paths = (d / "body.obj", d / "sock.obj", d / "region.json", d / "report.json")
            contents = (serialize(BODY), serialize(NORMAL), json.dumps(REGION).encode())
            for path, data in zip(paths, contents):
                path.write_bytes(data)
            tool = Path(__file__).with_name("toe_gap_diagnostic.py")
            cmd = [sys.executable, str(tool), "--body", str(paths[0]), "--stocking", str(paths[1]),
                   "--regions", str(paths[2]), "--output", str(paths[3]), "--samples", "32"]

            def run(extra=()):
                return subprocess.run(cmd + list(extra), capture_output=True, check=False)

            self.assertEqual(run(["--body-sha256", "f" * 64]).returncode, 2)
            self.assertFalse(paths[3].exists())
            good = run(["--body-sha256", sha(contents[0])])
            self.assertEqual(good.returncode, 0, good.stderr)
            report = paths[3].read_bytes()
            self.assertEqual(json.loads(report)["input_lineage"]["stocking_obj_sha256"], sha(contents[1]))
            self.assertEqual(run().returncode, 2)
            self.assertEqual(paths[3].read_bytes(), report)
            self.assertEqual(tuple(p.read_bytes() for p in paths[:3]), contents)


def subdivided_box(lo, hi, nx=6, ny=4, nz=6, top_warp=None):
    """Watertight, outward-wound subdivided box mesh for subregion controls."""
    x0, y0, z0 = lo
    x1, y1, z1 = hi
    xs = [x0 + (x1 - x0) * i / nx for i in range(nx + 1)]
    ys = [y0 + (y1 - y0) * i / ny for i in range(ny + 1)]
    zs = [z0 + (z1 - z0) * i / nz for i in range(nz + 1)]
    pts, idx_of, faces = [], {}, []

    def vid(ix, iy, iz):
        key = (ix, iy, iz)
        if key not in idx_of:
            px, py, pz = xs[ix], ys[iy], zs[iz]
            if top_warp is not None and iy == ny and 0 < ix < nx and 0 < iz < nz:
                py = top_warp(px, py, pz)
            idx_of[key] = len(pts)
            pts.append((px, py, pz))
        return idx_of[key]

    def quad(a, b, c, d):
        faces.extend(((a, b, c), (a, c, d)))

    for ix in range(nx):
        for iy in range(ny):
            quad(vid(ix, iy, nz), vid(ix + 1, iy, nz), vid(ix + 1, iy + 1, nz), vid(ix, iy + 1, nz))
            quad(vid(ix, iy, 0), vid(ix, iy + 1, 0), vid(ix + 1, iy + 1, 0), vid(ix + 1, iy, 0))
    for ix in range(nx):
        for iz in range(nz):
            quad(vid(ix, ny, iz), vid(ix, ny, iz + 1), vid(ix + 1, ny, iz + 1), vid(ix + 1, ny, iz))
            quad(vid(ix, 0, iz), vid(ix + 1, 0, iz), vid(ix + 1, 0, iz + 1), vid(ix, 0, iz + 1))
    for iy in range(ny):
        for iz in range(nz):
            quad(vid(nx, iy, iz), vid(nx, iy + 1, iz), vid(nx, iy + 1, iz + 1), vid(nx, iy, iz + 1))
            quad(vid(0, iy, iz), vid(0, iy, iz + 1), vid(0, iy + 1, iz + 1), vid(0, iy + 1, iz))
    return Mesh(tuple(pts), tuple(faces))


def two_toe_body():
    """Two watertight synthetic toes separated by an explicit 16 mm inter-toe cleft."""
    medial = subdivided_box((-.036, 0.0, 0.0), (-.008, .030, .080), nx=4, ny=4, nz=8)
    lateral = subdivided_box((.008, 0.0, 0.0), (.036, .030, .076), nx=4, ny=4, nz=8)
    return merge(medial, lateral)


def bridging_envelope(pad_dorsal=.002, pad_other=.002, cleft_sag=0.0):
    """Watertight continuous stocking envelope over two_toe_body with optional cleft sag."""
    def warp(px, py, pz):
        if cleft_sag > 0.0 and abs(px) < .007 and .022 < pz < .074:
            return py - cleft_sag * (1.0 - abs(px) / .007)
        return py

    return subdivided_box(
        (-.036 - pad_other, -pad_other, -pad_other),
        (.036 + pad_other, .030 + pad_dorsal, .080 + pad_other),
        nx=12,
        ny=4,
        nz=10,
        top_warp=warp if cleft_sag > 0.0 else None,
    )


def rodrigues_rotate(vec, axis, angle):
    alen = math.sqrt(sum(c * c for c in axis))
    kx, ky, kz = (c / alen for c in axis)
    vx, vy, vz = vec
    c, s = math.cos(angle), math.sin(angle)
    dot_kv = kx * vx + ky * vy + kz * vz
    cx, cy, cz = ky * vz - kz * vy, kz * vx - kx * vz, kx * vy - ky * vx
    return (
        vx * c + cx * s + kx * dot_kv * (1.0 - c),
        vy * c + cy * s + ky * dot_kv * (1.0 - c),
        vz * c + cz * s + kz * dot_kv * (1.0 - c),
    )


def transform_mesh(mesh, axis, angle, shift):
    def xf(p):
        r = rodrigues_rotate(p, axis, angle)
        return (r[0] + shift[0], r[1] + shift[1], r[2] + shift[2])

    return Mesh(tuple(xf(v) for v in mesh.vertices), mesh.faces)


def schema_v2_config(
    frame_name="left",
    side="left",
    origin=(0.0, 0.0, 0.0),
    lateral=(1.0, 0.0, 0.0),
    up=(0.0, 1.0, 0.0),
    forward=(0.0, 0.0, 1.0),
    fallback=None,
):
    frame_entry = {
        "side": side,
        "origin_m": list(origin),
        "lateral": list(lateral),
        "up": list(up),
        "forward": list(forward),
        "heel_s_m": -0.02,
        "toe_s_m": 0.080,
        "cut_s_m": 0.015 if fallback is None else None,
        "confidence": 0.0 if fallback is not None else 0.82,
        "unsupported_fallback": fallback,
        "distal_peaks_local_m": [] if fallback is not None else [
            [-0.022, 0.030, 0.072],
            [0.022, 0.030, 0.070],
        ],
        "foot_local_bounds_m": [-0.04, -0.005, -0.01, 0.04, 0.035, 0.085],
    }
    regions = [{
        "name": f"{frame_name}_forefoot",
        "kind": "local_box",
        "frame": frame_name,
        "selection_rule": "all_vertices",
        "side": side,
        "subregion": "forefoot_legacy",
        "subregion_role": "legacy_band",
        "span_suspension_allowed": False,
        "unsupported_reason": None,
        "local_min": [-0.10, -0.05, 0.005],
        "local_max": [0.10, 0.08, 0.12],
        "normal_sector": None,
    }]
    if fallback is not None:
        for sub_name, role, span_ok in (
            ("cut_ring", "cut_ring", False),
            ("toe_peak", "contact_expected", False),
            ("toe_dorsal", "contact_expected", False),
            ("toe_plantar", "contact_expected", False),
            ("toe_medial_margin", "contact_expected", False),
            ("toe_lateral_margin", "contact_expected", False),
            ("inter_toe_span", "span_suspension_allowed", True),
        ):
            regions.append({
                "name": f"{frame_name}_{sub_name}",
                "kind": "unsupported",
                "frame": frame_name,
                "side": side,
                "subregion": sub_name,
                "subregion_role": role,
                "span_suspension_allowed": span_ok,
                "unsupported_reason": fallback,
            })
    else:
        regions.extend([
            {
                "name": f"{frame_name}_cut_ring",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "cut_ring",
                "subregion_role": "cut_ring",
                "span_suspension_allowed": False,
                "unsupported_reason": None,
                "local_min": [-0.08, -0.04, 0.005],
                "local_max": [0.08, 0.07, 0.025],
                "normal_sector": None,
            },
            {
                "name": f"{frame_name}_toe_peak",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "toe_peak",
                "subregion_role": "contact_expected",
                "span_suspension_allowed": False,
                "unsupported_reason": None,
                "local_min": [-0.08, -0.04, 0.020],
                "local_max": [0.08, 0.07, 0.12],
                "normal_sector": {"axis": [0.0, 0.0, 1.0], "min_dot": 0.45},
            },
            {
                "name": f"{frame_name}_toe_dorsal",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "toe_dorsal",
                "subregion_role": "contact_expected",
                "span_suspension_allowed": False,
                "unsupported_reason": None,
                "local_min": [-0.08, 0.010, 0.015],
                "local_max": [0.08, 0.08, 0.12],
                "normal_sector": {"axis": [0.0, 1.0, 0.0], "min_dot": 0.45},
            },
            {
                "name": f"{frame_name}_toe_plantar",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "toe_plantar",
                "subregion_role": "contact_expected",
                "span_suspension_allowed": False,
                "unsupported_reason": None,
                "local_min": [-0.08, -0.04, 0.015],
                "local_max": [0.08, 0.020, 0.12],
                "normal_sector": {"axis": [0.0, -1.0, 0.0], "min_dot": 0.45},
            },
            {
                "name": f"{frame_name}_toe_medial_margin",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "toe_medial_margin",
                "subregion_role": "contact_expected",
                "span_suspension_allowed": False,
                "unsupported_reason": None,
                "local_min": [-0.08, -0.04, 0.015],
                "local_max": [0.0, 0.07, 0.12],
                "normal_sector": {"axis": [-1.0, 0.0, 0.0], "min_dot": 0.45},
            },
            {
                "name": f"{frame_name}_toe_lateral_margin",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "toe_lateral_margin",
                "subregion_role": "contact_expected",
                "span_suspension_allowed": False,
                "unsupported_reason": None,
                "local_min": [0.0, -0.04, 0.015],
                "local_max": [0.08, 0.07, 0.12],
                "normal_sector": {"axis": [1.0, 0.0, 0.0], "min_dot": 0.45},
            },
            {
                "name": f"{frame_name}_inter_toe_span",
                "kind": "local_box",
                "frame": frame_name,
                "selection_rule": "centroid",
                "side": side,
                "subregion": "inter_toe_span",
                "subregion_role": "span_suspension_allowed",
                "span_suspension_allowed": True,
                "span_bridge_chords_local_m": [[[-0.022, 0.030, 0.055], [0.022, 0.030, 0.055]]],
                "unsupported_reason": None,
                "local_boxes": [{"min": [-0.0075, -0.04, 0.020], "max": [0.0075, 0.07, 0.085]}],
                "normal_sector": None,
            },
        ])
    return {
        "schema": 2,
        "units": "m",
        "fixture": "synthetic_two_toe",
        "pose": "synthetic",
        "pose_preset": "neutral",
        "contact_mode": "baseline",
        "frames": {frame_name: frame_entry},
        "regions": regions,
        "dorsal_probes": [] if fallback is not None else [
            {
                "name": f"{frame_name}_inter_toe_chord_0",
                "frame": frame_name,
                "local_lateral_m": 0.0,
                "local_forward_m": 0.055,
            }
        ],
        "section_planes": {
            frame_name: {
                "transverse_cut_s_m": 0.015,
                "transverse_distal_s_m": 0.055,
                "sagittal_u_m": -0.022,
            }
        },
    }


def bilateral_mesh(mesh, offset=.20):
    right = Mesh(
        tuple((offset - x, y, z) for x, y, z in mesh.vertices),
        tuple((a, c, b) for a, b, c in mesh.faces),
    )
    return merge(mesh, right)


def bilateral_config(body_id="standard", pose_id="neutral", fallback=None):
    left = schema_v2_config(fallback=fallback)
    right = schema_v2_config(
        frame_name="right", side="right", origin=(.20, 0.0, 0.0),
        lateral=(-1.0, 0.0, 0.0), fallback=fallback,
    )
    left["frames"].update(right["frames"])
    left["regions"].extend(right["regions"])
    left["dorsal_probes"].extend(right["dorsal_probes"])
    left["section_planes"].update(right["section_planes"])
    left["fixture"] = body_id
    left["pose_preset"] = pose_id
    left["pose"] = "neutral_unskinned" if pose_id == "neutral" else pose_id
    return left


def nested_manifest(bodies=("standard",), poses=("neutral",), lods=(0,)):
    return {
        "schema": 2,
        "layout": "body_pose_nested",
        "contact_mode": "baseline",
        "bodies": list(bodies),
        "poses": list(poses),
        "lods": list(lods),
    }


class ToeGapSchemaV2AndSuiteTests(unittest.TestCase):
    def test_schema_v2_normal_sectors_and_right_foot_reflection(self):
        body = two_toe_body()
        healthy = bridging_envelope(pad_dorsal=.002, pad_other=.002)
        dorsal_inflated = bridging_envelope(pad_dorsal=.014, pad_other=.002)
        cfg = schema_v2_config()
        base_rep = analyze(body, healthy, cfg, samples=128, near_mm=4.0)
        rep = analyze(body, dorsal_inflated, cfg, samples=128, near_mm=4.0)
        self.assertEqual(rep["schema"], 2)
        # Only toe_dorsal should jump by ~12 mm; plantar, peak, and margins stay close to baseline.
        dorsal_jump = (
            rep["regions"]["left_toe_dorsal"]["stocking_to_body"]["unsigned_distance_mm"]["p50"]
            - base_rep["regions"]["left_toe_dorsal"]["stocking_to_body"]["unsigned_distance_mm"]["p50"]
        )
        self.assertGreater(dorsal_jump, 10.0)
        for sub_name in ("left_toe_plantar", "left_toe_peak", "left_toe_medial_margin", "left_toe_lateral_margin"):
            p50 = rep["regions"][sub_name]["stocking_to_body"]["unsigned_distance_mm"]["p50"]
            b50 = base_rep["regions"][sub_name]["stocking_to_body"]["unsigned_distance_mm"]["p50"]
            self.assertLess(abs(p50 - b50), 0.75, sub_name)
            self.assertEqual(rep["regions"][sub_name]["subregion_role"], "contact_expected")
            self.assertIsNone(rep["regions"][sub_name]["unsupported_reason"])

        # Right-foot reflected lateral axis (-X) must keep outward medial/lateral normal sectors exact.
        asym = subdivided_box((-.038, -.002, -.002), (.046, .032, .082), nx=10, ny=4, nz=8)
        right_cfg = schema_v2_config(frame_name="right", side="right", lateral=(-1.0, 0.0, 0.0))
        right_rep = analyze(body, asym, right_cfg, samples=128, near_mm=4.0)
        # Under right frame (lateral=-X), world +X wall (10 mm gap) is medial (-lateral),
        # while world -X wall (2 mm gap) is lateral (+lateral).
        medial_p50 = right_rep["regions"]["right_toe_medial_margin"]["stocking_to_body"]["unsigned_distance_mm"]["p50"]
        lateral_p50 = right_rep["regions"]["right_toe_lateral_margin"]["stocking_to_body"]["unsigned_distance_mm"]["p50"]
        self.assertGreater(medial_p50, 9.0)
        self.assertLess(lateral_p50, 3.0)

    def test_rotated_and_translated_posed_foot_frame_invariance(self):
        body = two_toe_body()
        sock = bridging_envelope(pad_dorsal=.002, pad_other=.002)
        base_cfg = schema_v2_config()
        # Prime sample count avoids exact rational prefix-area boundary ties on
        # equal-area synthetic grid faces where a 1-ULP rotation bit flips bisect_right.
        base_rep = analyze(body, sock, base_cfg, samples=131, near_mm=3.0)

        axis = (0.3, 0.8, -0.5)
        angle = 0.73
        shift = (0.42, -0.19, 0.35)
        posed_body = transform_mesh(body, axis, angle, shift)
        posed_sock = transform_mesh(sock, axis, angle, shift)
        posed_cfg = schema_v2_config(
            origin=shift,
            lateral=rodrigues_rotate((1.0, 0.0, 0.0), axis, angle),
            up=rodrigues_rotate((0.0, 1.0, 0.0), axis, angle),
            forward=rodrigues_rotate((0.0, 0.0, 1.0), axis, angle),
        )
        posed_rep = analyze(posed_body, posed_sock, posed_cfg, samples=131, near_mm=3.0)

        for rname, b_row in base_rep["regions"].items():
            p_row = posed_rep["regions"][rname]
            if b_row["stocking_forward_tip_delta_mm"] is None:
                self.assertIsNone(p_row["stocking_forward_tip_delta_mm"], rname)
            else:
                self.assertAlmostEqual(
                    b_row["stocking_forward_tip_delta_mm"],
                    p_row["stocking_forward_tip_delta_mm"],
                    places=9,
                    msg=rname,
                )
            for q in ("min", "p05", "p50", "p95", "max"):
                self.assertAlmostEqual(
                    b_row["legacy_unweighted_stocking_face_centroids_mm"][q],
                    p_row["legacy_unweighted_stocking_face_centroids_mm"][q],
                    places=9,
                    msg=f"{rname}/centroids/{q}",
                )
            for lane in ("stocking_to_body", "body_to_stocking"):
                self.assertEqual(b_row[lane]["candidate_faces"], p_row[lane]["candidate_faces"], rname)
                self.assertAlmostEqual(b_row[lane]["area_m2"], p_row[lane]["area_m2"], places=10)
                self.assertEqual(b_row[lane]["sign_class_counts"], p_row[lane]["sign_class_counts"], rname)
                if b_row[lane]["unsigned_distance_mm"] is None:
                    self.assertIsNone(p_row[lane]["unsigned_distance_mm"], f"{rname}/{lane}")
                    continue
                for q in ("min", "p05", "p50", "p95", "max"):
                    self.assertAlmostEqual(
                        b_row[lane]["unsigned_distance_mm"][q],
                        p_row[lane]["unsigned_distance_mm"][q],
                        places=9,
                        msg=f"{rname}/{lane}/{q}",
                    )
            if "span_bridge_metrics" in b_row:
                self.assertAlmostEqual(
                    b_row["span_bridge_metrics"]["min_stocking_vs_chord_up_mm"],
                    p_row["span_bridge_metrics"]["min_stocking_vs_chord_up_mm"],
                    places=9,
                )
        self.assertAlmostEqual(
            base_rep["dorsal_probes"]["left_inter_toe_chord_0"]["stocking_up_mm"],
            posed_rep["dorsal_probes"]["left_inter_toe_chord_0"]["stocking_up_mm"],
            places=9,
        )

    def test_non_orthonormal_frame_rejected(self):
        body = two_toe_body()
        sock = bridging_envelope()
        bad_cfg = schema_v2_config(lateral=(1.0, 0.2, 0.0))
        with self.assertRaises(ValueError):
            analyze(body, sock, bad_cfg, samples=32, near_mm=2.0)

    def test_subregion_negative_controls_inflated_penetrating_and_cleft_collapse(self):
        body = two_toe_body()
        cfg = schema_v2_config()

        healthy = analyze(body, bridging_envelope(.002, .002, 0.0), cfg, samples=128, near_mm=4.0)
        inflated = analyze(body, bridging_envelope(.018, .018, 0.0), cfg, samples=128, near_mm=4.0)
        penetrating = analyze(body, bridging_envelope(-.006, .002, 0.0), cfg, samples=128, near_mm=4.0)
        collapsed_mesh = bridging_envelope(.002, .002, cleft_sag=.018)
        self.assertTrue(Surface(collapsed_mesh).audit["parity_eligible_topology"])
        collapsed = analyze(body, collapsed_mesh, cfg, samples=128, near_mm=4.0)

        # Healthy control: near contact over both toes (~88% of dorsal span, since the
        # central 16 mm inter-toe cleft sits >4 mm below the bridging roof), zero inside.
        self.assertEqual(healthy["regions"]["left_toe_dorsal"]["stocking_to_body"]["sign_class_counts"], {"outside": 128})
        self.assertGreater(healthy["regions"]["left_toe_dorsal"]["stocking_to_body"]["sample_near_fraction_unsigned"], 0.80)
        self.assertGreaterEqual(
            healthy["regions"]["left_inter_toe_span"]["span_bridge_metrics"]["min_stocking_vs_chord_up_mm"], 1.5
        )
        self.assertEqual(healthy["regions"]["left_inter_toe_span"]["subregion_role"], "span_suspension_allowed")
        self.assertTrue(healthy["regions"]["left_inter_toe_span"]["span_suspension_allowed"])

        # Inflated negative control: large gap jump and near fraction collapses to ~0.
        for sub_name in ("left_toe_peak", "left_toe_dorsal", "left_toe_plantar"):
            self.assertGreater(
                inflated["regions"][sub_name]["stocking_to_body"]["unsigned_distance_mm"]["p50"],
                healthy["regions"][sub_name]["stocking_to_body"]["unsigned_distance_mm"]["p50"] + 12.0,
            )
            self.assertLess(
                inflated["regions"][sub_name]["stocking_to_body"]["sample_near_fraction_unsigned"], 0.05
            )

        # Penetrating negative control: dorsal subregion reports inside samples and negative signed distance.
        pen_dorsal = penetrating["regions"]["left_toe_dorsal"]["stocking_to_body"]
        self.assertGreater(pen_dorsal["sign_class_counts"].get("inside", 0), 20)
        self.assertLess(pen_dorsal["signed_known_distance_mm"]["min"], -4.0)

        # Collapsed-into-inter-toe-cleft negative control: stays non-penetrating (0 inside),
        # leaves medial/lateral margins intact, and drops sharply below bridge chord in inter_toe_span.
        for rname, rdata in collapsed["regions"].items():
            self.assertEqual(rdata["stocking_to_body"]["sign_class_counts"].get("inside", 0), 0, rname)
        self.assertLess(
            collapsed["regions"]["left_inter_toe_span"]["span_bridge_metrics"]["min_stocking_vs_chord_up_mm"],
            -12.0,
        )
        self.assertAlmostEqual(
            collapsed["regions"]["left_toe_medial_margin"]["stocking_to_body"]["unsigned_distance_mm"]["p50"],
            healthy["regions"]["left_toe_medial_margin"]["stocking_to_body"]["unsigned_distance_mm"]["p50"],
            places=6,
        )

    def test_generic_unsupported_fallback_does_not_guess_anatomy(self):
        body = two_toe_body()
        sock = bridging_envelope()
        cfg = schema_v2_config(fallback="UnsupportedDistalTransition")
        rep = analyze(body, sock, cfg, samples=64, near_mm=2.0)
        self.assertGreater(rep["regions"]["left_forefoot"]["stocking_to_body"]["candidate_faces"], 0)
        for sub_name in (
            "left_cut_ring", "left_toe_peak", "left_toe_dorsal", "left_toe_plantar",
            "left_toe_medial_margin", "left_toe_lateral_margin", "left_inter_toe_span",
        ):
            row = rep["regions"][sub_name]
            self.assertEqual(row["unsupported_reason"], "UnsupportedDistalTransition")
            self.assertEqual(row["stocking_to_body"]["candidate_faces"], 0)
            self.assertEqual(row["stocking_to_body"]["sample_count"], 0)
            self.assertIsNone(row["stocking_to_body"]["unsigned_distance_mm"])
            self.assertIsNone(row["stocking_to_body"]["signed_known_distance_mm"])
            self.assertIsNone(row["stocking_to_body"]["sample_near_fraction_unsigned"])
        with tempfile.TemporaryDirectory() as tmp:
            svg_dir = Path(tmp) / "svgs"
            files = write_contour_svgs(Surface(body), Surface(sock), cfg, rep, svg_dir)
            self.assertEqual(files, ["left_contours.svg"])
            svg_text = (svg_dir / "left_contours.svg").read_text(encoding="utf-8")
            self.assertIn("fallback: UnsupportedDistalTransition", svg_text)
            ET.fromstring(svg_text)

    def test_svg_contour_generation_deterministic_and_no_overwrite(self):
        body = two_toe_body()
        sock = bridging_envelope()
        cfg = schema_v2_config()
        tool = Path(__file__).with_name("toe_gap_diagnostic.py")
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            b_p, s_p, r_p = d / "body.obj", d / "sock.obj", d / "regions.json"
            b_p.write_bytes(serialize(body))
            s_p.write_bytes(serialize(sock))
            r_p.write_bytes(json.dumps(cfg).encode())

            svg_a, svg_b = d / "svg_a", d / "svg_b"
            out_a, out_b = d / "rep_a.json", d / "rep_b.json"
            for out_p, svg_p in ((out_a, svg_a), (out_b, svg_b)):
                res = subprocess.run(
                    [sys.executable, str(tool), "--body", str(b_p), "--stocking", str(s_p),
                     "--regions", str(r_p), "--output", str(out_p), "--samples", "32",
                     "--svg-dir", str(svg_p)],
                    capture_output=True, check=False,
                )
                self.assertEqual(res.returncode, 0, res.stderr)

            bytes_a = (svg_a / "left_contours.svg").read_bytes()
            bytes_b = (svg_b / "left_contours.svg").read_bytes()
            self.assertEqual(bytes_a, bytes_b)
            root = ET.fromstring(bytes_a)
            paths = [el for el in root.iter() if el.tag.endswith("path")]
            self.assertGreaterEqual(len(paths), 6)
            text = bytes_a.decode("utf-8")
            for heading in ("Top View", "Side View", "Transverse Sections", "Sagittal Section"):
                self.assertIn(heading, text)

            # Reusing existing --svg-dir must fail closed without overwriting.
            reuse = subprocess.run(
                [sys.executable, str(tool), "--body", str(b_p), "--stocking", str(s_p),
                 "--regions", str(r_p), "--output", str(d / "rep_c.json"), "--samples", "32",
                 "--svg-dir", str(svg_a)],
                capture_output=True, check=False,
            )
            self.assertEqual(reuse.returncode, 2)
            self.assertEqual((svg_a / "left_contours.svg").read_bytes(), bytes_a)

    def test_suite_runner_gates_missing_penetration_collapse_inflation_and_fallback(self):
        body = two_toe_body()
        healthy_sock = bridging_envelope(.002, .002, 0.0)
        suite_tool = Path(__file__).with_name("toe_gap_suite.py")

        def build_tree(root, overrides=None):
            overrides = overrides or {}
            root.mkdir()
            bodies = ("standard", "generic", "athletic")
            poses = ("neutral", "high_heel")
            for bid in bodies:
                for pid in poses:
                    cdir = root / bid / pid
                    cdir.mkdir(parents=True)
                    b_mesh = overrides.get((bid, pid, "body"), body)
                    (cdir / "body.obj").write_bytes(serialize(bilateral_mesh(b_mesh)))
                    fb = overrides.get((bid, pid, "fallback"), "UnsupportedDistalTransition" if bid == "generic" else None)
                    cfg = bilateral_config(bid, pid, fb)
                    (cdir / "regions.json").write_bytes(json.dumps(cfg).encode())
                    for lod in (0, 1, 2):
                        s_mesh = overrides.get((bid, pid, lod), healthy_sock)
                        (cdir / f"stocking-lod{lod}.obj").write_bytes(serialize(bilateral_mesh(s_mesh)))
            (root / "suite-manifest.json").write_text(
                json.dumps(nested_manifest(bodies, poses, (0, 1, 2))), encoding="utf-8"
            )

        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)

            # 1. Healthy tree passes all hard gates + generates JSON, Markdown, and SVGs.
            ok_tree = d / "ok_tree"
            build_tree(ok_tree)
            ok_json, ok_md, ok_svg = d / "ok.json", d / "ok.md", d / "ok_svg"
            res = subprocess.run(
                [sys.executable, str(suite_tool), "--input-dir", str(ok_tree),
                 "--samples", "32", "--output-json", str(ok_json),
                 "--output-md", str(ok_md), "--svg-dir", str(ok_svg)],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            ok_rep = json.loads(ok_json.read_text(encoding="utf-8"))
            self.assertTrue(ok_rep["summary"]["gate_passed"])
            self.assertEqual(ok_rep["summary"]["total_cases"], 18)
            self.assertEqual(ok_rep["summary"]["unsupported_fallback_cases"], 6)
            self.assertEqual(ok_rep["thresholds"]["calibration_issue_ref"], "#19")
            md_text = ok_md.read_text(encoding="utf-8")
            self.assertIn("#19", md_text)
            self.assertIn("fallback:UnsupportedDistalTransition", md_text)
            for side in ("left", "right"):
                self.assertTrue(
                    (ok_svg / "standard" / "neutral" / "lod0" / f"{side}_contours.svg").is_file()
                )
            self.assertTrue(all(len(case["regions"]) == 16 for case in ok_rep["cases"]))

            # 2. Missing input file fails closed with exit code 2 and writes no partial JSON.
            miss_tree = d / "miss_tree"
            build_tree(miss_tree)
            (miss_tree / "athletic" / "high_heel" / "stocking-lod2.obj").unlink()
            miss_json = d / "miss.json"
            miss_res = subprocess.run(
                [sys.executable, str(suite_tool), "--input-dir", str(miss_tree),
                 "--samples", "32", "--output-json", str(miss_json)],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(miss_res.returncode, 2)
            self.assertFalse(miss_json.exists())

            # 3. Penetration fails closed with exit code 1 while writing diagnostic receipt.
            pen_tree = d / "pen_tree"
            build_tree(pen_tree, {("standard", "high_heel", 1): bridging_envelope(-.006, .002, 0.0)})
            pen_json = d / "pen.json"
            pen_res = subprocess.run(
                [sys.executable, str(suite_tool), "--input-dir", str(pen_tree),
                 "--samples", "32", "--bodies", "standard", "--poses", "high_heel",
                 "--lods", "1", "--output-json", str(pen_json)],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(pen_res.returncode, 1)
            pen_rep = json.loads(pen_json.read_text(encoding="utf-8"))
            self.assertFalse(pen_rep["summary"]["gate_passed"])
            self.assertGreater(pen_rep["summary"]["total_penetration_inside_samples"], 0)

            # 4. Non-penetrating inter-toe cleft collapse fails closed with exit code 1.
            col_tree = d / "col_tree"
            build_tree(col_tree, {("athletic", "neutral", 0): bridging_envelope(.002, .002, .018)})
            col_rep = run_suite(col_tree, "athletic", "neutral", "0", samples=32)
            self.assertFalse(col_rep["summary"]["gate_passed"])
            self.assertEqual(col_rep["summary"]["total_penetration_inside_samples"], 0)
            self.assertTrue(any("inter-toe bridge collapse" in f for f in col_rep["summary"]["hard_failures"]))

            # 5. Gross envelope inflation and unexpected fallback on standard fail closed.
            inf_tree = d / "inf_tree"
            build_tree(inf_tree, {("standard", "neutral", 0): bridging_envelope(.022, .022, 0.0)})
            inf_rep = run_suite(inf_tree, "standard", "neutral", "0", samples=32)
            self.assertFalse(inf_rep["summary"]["gate_passed"])
            self.assertTrue(any("gross envelope inflation" in f for f in inf_rep["summary"]["hard_failures"]))

            fb_tree = d / "fb_tree"
            build_tree(fb_tree, {("standard", "neutral", "fallback"): "UnresolvedDistalPeaks"})
            with self.assertRaisesRegex(ValueError, "unexpected left frame fallback"):
                run_suite(fb_tree, "standard", "neutral", "0", samples=32)


    def test_shared_vector_helpers_preserve_six_term_quadratic_features(self):
        a = (1, 2, 3, 4, 5, 6)
        b = (6, 5, 4, 3, 2, 1)
        self.assertEqual(dot(a, b), 56)
        self.assertAlmostEqual(dot(a, (0, 0, 0, .004, -.002, .003)), .024)
        self.assertEqual(add(a, b), (7,) * 6)
        self.assertEqual(sub(a, b), (-5, -3, -1, 1, 3, 5))
        self.assertEqual(scale(a, 2), (2, 4, 6, 8, 10, 12))
        self.assertEqual(norm2(a), 91)

    def test_manifest_plan_refuses_empty_duplicate_or_unknown_dimensions(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            manifest = d / "suite-manifest.json"
            mutations = (
                {"bodies": []}, {"poses": []}, {"lods": []},
                {"bodies": ["standard", "standard"]},
                {"bodies": ["../standard"]}, {"poses": ["high_heel", "high_heel"]},
                {"poses": ["squat"]}, {"lods": [0, 0]}, {"lods": [True]},
                {"lods": ["0"]}, {"lods": [3]}, {"schema": True},
                {"layout": "flat_neutral"}, {"contact_mode": "other"},
            )
            for typo in mutations:
                with self.subTest(typo=typo):
                    manifest.write_text(json.dumps({**nested_manifest(), **typo}), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        discover_plan(d, None, None, None)
            manifest.write_text(json.dumps(nested_manifest()), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "outside the suite manifest"):
                discover_plan(d, None, "high_heel", None)

    def test_suite_refuses_missing_identity_topology_and_bridge_evidence(self):
        body = two_toe_body()
        sock = bridging_envelope()
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            case_dir = d / "standard" / "neutral"
            case_dir.mkdir(parents=True)
            (d / "suite-manifest.json").write_text(json.dumps(nested_manifest()), encoding="utf-8")
            body_path, sock_path, cfg_path = (
                case_dir / name for name in ("body.obj", "stocking-lod0.obj", "regions.json")
            )
            body_path.write_bytes(serialize(bilateral_mesh(body)))
            sock_path.write_bytes(serialize(bilateral_mesh(sock)))

            def save(config):
                cfg_path.write_text(json.dumps(config), encoding="utf-8")

            for field, bad_value in (("fixture", "athletic"), ("pose_preset", "high_heel"),
                                     ("contact_mode", "toe_contact"), ("schema", 1)):
                with self.subTest(field=field):
                    cfg = bilateral_config()
                    cfg[field] = bad_value
                    save(cfg)
                    with self.assertRaises(ValueError):
                        run_suite(d, samples=32)

            cfg = bilateral_config()
            cfg["regions"].pop()
            save(cfg)
            with self.assertRaisesRegex(ValueError, "all bilateral"):
                run_suite(d, samples=32)

            cfg = bilateral_config()
            cfg["regions"][-1]["frame"] = "left"
            save(cfg)
            with self.assertRaisesRegex(ValueError, "mismatched region"):
                run_suite(d, samples=32)

            cfg = bilateral_config()
            left_span = next(row for row in cfg["regions"] if row["name"] == "left_inter_toe_span")
            left_span.pop("span_bridge_chords_local_m")
            save(cfg)
            report = run_suite(d, samples=32)
            self.assertFalse(report["summary"]["gate_passed"])
            self.assertTrue(any("missing or incomplete inter-toe bridge" in msg
                                for msg in report["summary"]["hard_failures"]))

            left_span["span_bridge_chords_local_m"] = [[[-.022, .030, .055], [.022, .030, .100]]]
            save(cfg)
            report = run_suite(d, samples=32)
            bridge = report["cases"][0]["regions"]["left_inter_toe_span"]["span_bridge_metrics"]
            hits = bridge["chords"][0]["stocking_stations_sampled"]
            self.assertGreater(hits, 0)
            self.assertLess(hits, bridge["stations_per_chord"])
            self.assertFalse(report["summary"]["gate_passed"])

            save(bilateral_config())
            sock_path.write_bytes(serialize(bilateral_mesh(bridging_envelope(-.006, .002))))
            # Opening a single body face must not hide real penetration behind Unknown.
            body_path.write_bytes(serialize(bilateral_mesh(Mesh(body.vertices, body.faces[:-1]))))
            opened = run_suite(d, samples=32)
            self.assertFalse(opened["summary"]["gate_passed"])
            self.assertTrue(any("not eligible for signed parity" in msg
                                for msg in opened["summary"]["hard_failures"]))
            self.assertGreater(opened["cases"][0]["regions"]["left_toe_dorsal"]["stocking_to_body"]
                               ["sign_class_counts"].get("unknown_topology", 0), 0)

            body_path.write_bytes(serialize(bilateral_mesh(body)))
            closed = run_suite(d, samples=32)
            self.assertFalse(closed["summary"]["gate_passed"])
            self.assertGreater(closed["summary"]["total_penetration_inside_samples"], 0)

    def test_suite_requires_both_frame_fallback_and_confidence_witnesses(self):
        missing = object()
        for body_id in ("standard", "athletic", "generic"):
            fallback = "UnsupportedDistalTransition" if body_id == "generic" else None
            cfg = bilateral_config(body_id, fallback=fallback)
            self.assertEqual(validate_case_config(cfg, body_id, "neutral", 2, "baseline"),
                             (2, "baseline"))

            fallback_controls = (missing, None, "MissingSide") if body_id == "generic" else (
                missing, "UnsupportedDistalTransition", "UnresolvedDistalPeaks"
            )
            confidence_controls = (missing, False, True, "0", None, float("nan"),
                                   float("inf"), float("-inf"), -0.01, 1.01)
            confidence_controls += (0.5, 1) if body_id == "generic" else (0, 0.0)
            for side in ("left", "right"):
                for field, controls in (("unsupported_fallback", fallback_controls),
                                        ("confidence", confidence_controls)):
                    for bad in controls:
                        with self.subTest(body=body_id, side=side, field=field, bad=bad):
                            cfg = bilateral_config(body_id, fallback=fallback)
                            if bad is missing:
                                cfg["frames"][side].pop(field)
                            else:
                                cfg["frames"][side][field] = bad
                            match = "frame fallback" if field == "unsupported_fallback" else "frame confidence"
                            with self.assertRaisesRegex(ValueError, match):
                                validate_case_config(cfg, body_id, "neutral", 2, "baseline")

    def test_suite_preserves_flat_legacy_bilateral_schema_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            case_dir = d / "standard"
            case_dir.mkdir()
            (case_dir / "body.obj").write_bytes(serialize(bilateral_mesh(two_toe_body())))
            (case_dir / "stocking-lod0.obj").write_bytes(serialize(bilateral_mesh(bridging_envelope())))
            cfg = {
                "schema": 1,
                "fixture": "standard",
                "pose": "neutral_unskinned",
                "units": "m",
                "regions": [
                    {"name": "left_forefoot", "min": [-.06, -.01, -.01], "max": [.06, .05, .10]},
                    {"name": "right_forefoot", "min": [.14, -.01, -.01], "max": [.26, .05, .10]},
                ],
            }
            (case_dir / "regions.json").write_text(json.dumps(cfg), encoding="utf-8")
            report = run_suite(d, "standard", None, "0", samples=32)
            self.assertEqual(report["config"]["layout"], "flat_neutral")
            self.assertEqual(report["summary"]["total_cases"], 1)
            self.assertTrue(report["summary"]["gate_passed"], report["summary"]["hard_failures"])
            self.assertEqual(report["cases"][0]["schema"], 1)

    def test_svg_rejects_unsafe_frame_and_region_names_before_directory_creation(self):
        body = Surface(two_toe_body())
        sock = Surface(bridging_envelope())
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            for schema in (1, 2):
                for name in ("../outside", "/absolute", "a\\b", "a:b"):
                    with self.subTest(schema=schema, name=name):
                        cfg = (
                            {"schema": 1, "regions": [{"name": name}]}
                            if schema == 1 else {"schema": 2, "frames": {name: {}}}
                        )
                        with self.assertRaisesRegex(ValueError, "safe filename"):
                            write_contour_svgs(body, sock, cfg, {}, d / "new-svg")
                        self.assertFalse((d / "new-svg").exists())
            with self.assertRaisesRegex(ValueError, "case-insensitive"):
                write_contour_svgs(body, sock, {"schema": 2, "frames": {"Left": {}, "left": {}}},
                                   {}, d / "new-svg")
            self.assertEqual(list(d.iterdir()), [])



class ToeGapPairedDiagnosticTests(unittest.TestCase):
    @staticmethod
    def panels(z0, z1):
        return Surface(Mesh(
            ((-.03, -.03, z0), (-.01, -.03, z0), (-.03, -.01, z0),
             (.01, .01, z1), (.03, .01, z1), (.01, .03, z1)),
            ((0, 1, 2), (3, 4, 5)),
        ))

    def test_paired_quantiles_do_not_confuse_selection_with_actual_displacement(self):
        body = Surface(box((-.1, -.1, -.1), (.1, .1, 0)))
        baseline = self.panels(.003, .04)
        contact = self.panels(.002, .04)
        before_ids, after_ids = [0], [0, 1]
        baseline_distances = [body.distance(x) for x in area_samples(baseline, before_ids, 32)]
        independent_after = [body.distance(x) for x in area_samples(contact, after_ids, 32)]
        self.assertAlmostEqual(max(baseline_distances), .003)
        self.assertAlmostEqual(sorted(independent_after)[30], .04)
        report = compare_support(body, baseline, contact, before_ids, after_ids, 32)
        self.assertEqual(report["added_face_indices"], [1])
        self.assertEqual(report["removed_face_indices"], [])
        self.assertEqual(report["common_fraction_of_baseline_area"], 1)
        for cohort in ("fixed_baseline", "fixed_common"):
            self.assertAlmostEqual(report[cohort]["change_of_quantile_mm"]["p95"], -1)
            self.assertEqual(
                report[cohort]["pair_counts"], {"closer": 32, "unchanged": 0, "farther": 0}
            )

    def test_paired_true_farther_and_empty_or_degenerate_support(self):
        body = Surface(box((-.1, -.1, -.1), (.1, .1, 0)))
        baseline = self.panels(.003, .04)
        worse = self.panels(.004, .04)
        report = compare_support(body, baseline, worse, [0], [0], 32)
        self.assertAlmostEqual(report["fixed_common"]["paired_point_delta_mm"]["p50"], 1)
        self.assertEqual(report["fixed_common"]["pair_counts"]["farther"], 32)
        with self.assertRaisesRegex(ValueError, "empty common"):
            compare_support(body, baseline, worse, [0], [1], 32)
        with self.assertRaisesRegex(ValueError, "becomes degenerate"):
            mesh = worse.mesh
            folded = Surface(Mesh((mesh.vertices[0],) * 3 + mesh.vertices[3:], mesh.faces))
            compare_support(body, baseline, folded, [0], [0], 32)

    def make_pair(self, root):
        paths = []
        for mode in ("baseline", "toe_contact"):
            src = root / mode
            case = src / "standard" / "neutral"
            case.mkdir(parents=True)
            manifest = nested_manifest()
            manifest["contact_mode"] = mode
            cfg = bilateral_config()
            cfg["contact_mode"] = mode
            (src / "suite-manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
            (case / "regions.json").write_text(json.dumps(cfg), encoding="utf-8")
            (case / "recipe.rsk.json").write_text('{"paired_test":true}', encoding="utf-8")
            (case / "body.obj").write_bytes(serialize(bilateral_mesh(two_toe_body())))
            (case / "stocking-lod0.obj").write_bytes(serialize(bilateral_mesh(bridging_envelope())))
            receipt = root / f"{mode}.json"
            receipt.write_text(json.dumps(run_suite(src, samples=32)), encoding="utf-8")
            paths.append((src, case, receipt))
        return paths

    def test_paired_nested_receipt_accepts_identical_and_rejects_source_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (b_src, _, b_receipt), (c_src, c_case, c_receipt) = self.make_pair(root)
            opts = (b_src, c_src, b_receipt, c_receipt, "standard", "neutral", "0", "right_toe_peak", 32)
            report = run_paired(*opts)
            self.assertEqual(report["schema"], "reachin.toe-gap-paired-diagnostic.v1")
            self.assertEqual(report["cases"][0]["regions"][0]["fixed_baseline"]["pair_counts"]["unchanged"], 32)
            self.assertIn("do not certify", report["scope"])
            for file, message in (
                ("recipe.rsk.json", "recipe bytes differ"),
                ("body.obj", "body OBJ"),
                ("stocking-lod0.obj", "input SHA mismatch"),
            ):
                with self.subTest(file=file):
                    path = c_case / file
                    original = path.read_bytes()
                    path.write_bytes(original + b"\n")
                    try:
                        with self.assertRaisesRegex(ValueError, message):
                            run_paired(*opts)
                    finally:
                        path.write_bytes(original)
            # A new matching digest cannot make reordered topology a valid pair.
            stock = c_case / "stocking-lod0.obj"
            mesh = obj(stock.read_bytes())
            changed = serialize(Mesh(mesh.vertices, tuple(reversed(mesh.faces))))
            stock.write_bytes(changed)
            modified = json.loads(c_receipt.read_bytes())
            modified["cases"][0]["input_lineage"]["stocking_obj_sha256"] = sha(changed)
            c_receipt.write_text(json.dumps(modified), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "face index array"):
                run_paired(*opts)

    def test_paired_cli_refuses_bad_receipt_without_creating_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (b_src, _, b_receipt), (c_src, _, c_receipt) = self.make_pair(root)
            modified = json.loads(c_receipt.read_bytes())
            modified["cases"][0]["input_lineage"]["body_obj_sha256"] = "0" * 64
            c_receipt.write_text(json.dumps(modified), encoding="utf-8")
            target = root / "paired.json"
            invoke = [
                sys.executable, str(Path(__file__).with_name("toe_gap_paired.py")),
                "--baseline-dir", str(b_src), "--contact-dir", str(c_src),
                "--baseline-receipt", str(b_receipt), "--contact-receipt", str(c_receipt),
                "--bodies", "standard", "--samples", "32", "--output", str(target),
            ]
            failed = subprocess.run(invoke, capture_output=True, text=True, check=False)
            self.assertEqual(failed.returncode, 2, failed.stderr)
            self.assertIn("input SHA mismatch", failed.stderr)
            self.assertFalse(target.exists())
            target.write_bytes(b"original")
            blocked = subprocess.run(invoke, capture_output=True, text=True, check=False)
            self.assertEqual(blocked.returncode, 2, blocked.stderr)
            self.assertIn("already exists", blocked.stderr)
            self.assertEqual(target.read_bytes(), b"original")


if __name__ == "__main__":
    unittest.main()
