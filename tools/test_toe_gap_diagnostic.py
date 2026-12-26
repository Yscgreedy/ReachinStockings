"""Synthetic geometry controls for #118A; no material or calibration claims."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from toe_gap_diagnostic import Mesh, Surface, analyze, area_samples, obj, point_triangle2, sha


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


if __name__ == "__main__":
    unittest.main()
