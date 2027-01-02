"""Fast portable guards for the #115 ordinary GLB linear control."""

import copy
import json
import math
import struct
import tempfile
import unittest
from pathlib import Path

import numpy as np

from geometry_budget import (
    MAX_TRIANGLES, MODES, TEXTURES, compare_pixels, package, pair,
)


# Independent ordered integer witnesses, in quarter cells, for one known CCW
# face. Includes a reindexed vertex table to emulate GLB tangent-domain splits.
ONE = [((0, 0), (4, 0), (0, 4))]
FOUR = [((0, 0), (2, 0), (0, 2)), ((2, 0), (2, 2), (0, 2)),
        ((0, 2), (2, 2), (0, 4)), ((2, 0), (4, 0), (2, 2))]
SIXTEEN = [
    ((0, 0), (1, 0), (0, 1)), ((1, 0), (1, 1), (0, 1)),
    ((0, 1), (1, 1), (0, 2)), ((1, 1), (1, 2), (0, 2)),
    ((0, 2), (1, 2), (0, 3)), ((1, 2), (1, 3), (0, 3)),
    ((0, 3), (1, 3), (0, 4)), ((1, 0), (2, 0), (1, 1)),
    ((2, 0), (2, 1), (1, 1)), ((1, 1), (2, 1), (1, 2)),
    ((2, 1), (2, 2), (1, 2)), ((1, 2), (2, 2), (1, 3)),
    ((2, 0), (3, 0), (2, 1)), ((3, 0), (3, 1), (2, 1)),
    ((2, 1), (3, 1), (2, 2)), ((3, 0), (4, 0), (3, 1)),
]


def fake_glb(count, image=b"texture", animations=None, stride=1, change=None):
    unit = {1: ONE, 4: FOUR, 16: SIXTEEN}[stride]
    points = np.array([(x/4, y/4, i/1024)
                       for i in range(math.ceil(count / stride))
                       for child in unit for x, y in child][:count * 3], dtype="<f4")
    indices = np.arange(len(points)-1, -1, -1, dtype="<u4")
    if change == "displaced":
        points[1][2] += .25
    elif change == "flip":
        indices[[0, 1]] = indices[[1, 0]]
    elif change == "duplicate":
        indices[3:6] = indices[:3]
    elif change == "out-of-range-index":
        indices[0] = len(points)
    pos, idx = points[::-1].tobytes(), indices.tobytes()
    binary = pos + idx + image
    doc = {
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos)},
            {"buffer": 0, "byteOffset": len(pos), "byteLength": len(idx)},
            {"buffer": 0, "byteOffset": len(pos) + len(idx), "byteLength": len(image)},
        ],
        "accessors": [
            {"bufferView": 0, "type": "VEC3", "componentType": 5126, "count": len(points)},
            {"bufferView": 1, "type": "SCALAR", "componentType": 5125, "count": 3 * count},
        ],
        "meshes": [{"primitives": [{"indices": 1, "attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}], "images": [{"mimeType": "image/png", "bufferView": 2}],
    }
    if animations:
        doc["animations"] = animations
    data = json.dumps(doc).encode()
    data += b" " * (-len(data) % 4)
    payload = binary + b"\0" * (-len(binary) % 4)
    return (struct.pack("<4sIII4s", b"glTF", 2, 28 + len(data) + len(payload), len(data), b"JSON")
            + data + struct.pack("<I4s", len(payload), b"BIN\0") + payload)


def fake_package(path, mode, orig=200, **kwargs):
    count = orig * MODES[mode]
    (path / "textures").mkdir(parents=True)
    for name in TEXTURES:
        (path / "textures" / name).write_bytes(name.encode())
    recipe = {
        "export": {"render_triangle_budget": {"mode": mode}, "fit_basis": "target_neutral"},
        "pose": {"preset": "a_pose", "knee_bend": 0, "hip_shift": 0, "heel_arch": 0,
                 "animate_walk": False},
        "silhouette": {"thigh_squish": 0},
    }
    manifest = {
        "body_mesh_source": "builtin_cc0_female_lower",
        "accessories": {"count": 0, "part_count": 0},
        "lod_budgets": {"lod0_tris": count, "accessory_lod0_tris": 0},
        "render_triangle_budget": {
            "original_triangles": orig, "target_triangles": count, "actual_triangles": count,
            "subdivision_levels": tuple(MODES).index(mode), "shortfall": None,
        },
    }
    (path / "recipe.rsk.json").write_text(json.dumps(recipe))
    (path / "manifest.json").write_text(json.dumps(manifest))
    (path / "openpbr_material.json").write_text("{}")
    (path / "stocking_lod0.glb").write_bytes(fake_glb(count, stride=MODES[mode], **kwargs))
    return path


class GeometryBudgetTest(unittest.TestCase):
    def test_adjacent_pairs_and_no_skip(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            a, b, c = [package(fake_package(root / mode, mode)) for mode in MODES]
            self.assertEqual([v["count"] for v in (a, b, c)], [200, 800, 3200])
            pair(a, b)
            pair(b, c, a)
            with self.assertRaisesRegex(ValueError, "needs the original"):
                pair(b, c)
            for x, y in ((a, c), (b, a), (b, b)):
                with self.assertRaisesRegex(ValueError, "adjacent"):
                    pair(x, y)

    def test_embedded_image_drift_and_recipe_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            a = package(fake_package(root / "a", "original"))
            b = package(fake_package(root / "b", "4x", image=b"changed"))
            with self.assertRaisesRegex(ValueError, "embedded_material"):
                pair(a, b)
            b["embedded_material"] = copy.deepcopy(a["embedded_material"])
            b["recipe"]["pose"]["preset"] = "relaxed"
            with self.assertRaisesRegex(ValueError, "recipe"):
                pair(a, b)

    def test_readback_refuses_claimed_budget_over_cap_and_wrong_mesh_count(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = fake_package(root / "big", "16x", orig=MAX_TRIANGLES // 16 + 1)
            with self.assertRaisesRegex(ValueError, "budget"):
                package(path)
            path = fake_package(root / "wrong", "4x")
            (path / "stocking_lod0.glb").write_bytes(fake_glb(799))
            with self.assertRaisesRegex(ValueError, "count"):
                package(path)

    def test_actual_position_or_index_tampering_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            a = package(fake_package(root / "original", "original", orig=1))
            for case in ("displaced", "flip", "duplicate"):
                with self.subTest(case=case):
                    b = package(fake_package(root / case, "4x", orig=1, change=case))
                    with self.assertRaisesRegex(ValueError, "POSITION/index witness"):
                        pair(a, b)
            path = fake_package(root / "bad-index", "4x", orig=1, change="out-of-range-index")
            with self.assertRaisesRegex(ValueError, "indices or positions"):
                package(path)

    def test_animated_glb_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = fake_package(Path(tmp) / "anim", "original", animations=[{}])
            with self.assertRaisesRegex(ValueError, "neutral engineering"):
                package(path)

    def test_pixel_masks_and_render_noise_are_independent(self):
        mask = {k: np.ones((5, 5), dtype=int) for k in ("owner", "side", "region")}
        mask["bare_owner"] = np.full((5, 5), 2, dtype=int)
        other = copy.deepcopy(mask)
        other["owner"][0, 0] = 0
        a = np.zeros((5, 5), dtype=float)
        b = a + .03
        report = compare_pixels(a, b, a.copy(), a + .01, mask, other, np)
        self.assertEqual(report["first_hit_symmetric_difference_pixels"], 1)
        self.assertEqual(report["common_pixels"]["pixels"], 24)
        self.assertAlmostEqual(report["common_pixels"]["p95_abs_luma"], .03)
        self.assertAlmostEqual(report["same_seed_replay"]["p95_abs_luma"], 0)
        self.assertAlmostEqual(report["independent_seed"]["p95_abs_luma"], .01)
        self.assertEqual(report["regions"][1]["candidate"]["status"], "insufficient")
        other["bare_owner"][0, 0] = 3
        with self.assertRaisesRegex(ValueError, "backing"):
            compare_pixels(a, b, a.copy(), a + .01, mask, other, np)


if __name__ == "__main__":
    unittest.main()
