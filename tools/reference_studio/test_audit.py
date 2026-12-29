import copy
import json
import unittest
from pathlib import Path

import numpy as np

if __package__:
    from .audit import mask_audit
else:
    from audit import mask_audit


class FirstHitContract(unittest.TestCase):
    def setUp(self):
        inside = np.zeros((8, 10), bool)
        inside[1:7, 1:9] = True
        owner = inside.astype("u1")
        self.m = {
            "owner": owner,
            "side": owner.copy(),
            "region": owner.copy(),
            "bare_owner": 2 * owner,
            "paired_skin": inside.copy(),
            "source_face": np.where(inside, 37, -1),
            "source_triangle": np.where(inside, 0, -1),
            "stock_triangle_vertices": np.array([[5, 7, 9]]),
            "abs_ndotv": np.where(inside, 0.25, np.nan),
            "barycentric": np.where(inside[..., None], [0.2, 0.3, 0.5], np.nan),
        }
        self.m["side"][:, 5:] *= 2
        self.m["region"][3:6, :] *= 3
        self.m["bare_owner"][2, 2] = 3
        self.m["paired_skin"][2, 2] = False

    def test_occlusion_and_anchors(self):
        mask = self.m
        table = mask_audit(mask)
        self.assertNotIn(
            "ankle",
            [k for k, v in table["right"].items() if v["median_nearest_px_top_left"]],
        )
        for side, labels in table.items():
            for region, entry in labels.items():
                center = entry["median_nearest_px_top_left"]
                if center:
                    x, y = center
                    self.assertTrue(mask["paired_skin"][y, x])
        self.assertEqual(
            sum(q["paired"] for zones in table.values() for q in zones.values()), 47
        )

    def test_rejects_false_coverage_and_bad_source(self):
        for field, loc, value in (
            ("paired_skin", (2, 2), True),
            ("side", (0, 0), 2),
            ("source_face", (1, 1), -1),
            ("barycentric", (2, 3), [0, 0, 0.4]),
            ("abs_ndotv", (2, 3), 1.1),
            ("source_triangle", (2, 3), 1),
            ("owner", (0, 0), 7),
        ):
            with self.subTest(field=field):
                m = copy.deepcopy(self.m)
                m[field][loc] = value
                with self.assertRaises(ValueError):
                    mask_audit(m)

    def test_frozen_specs_are_private_artifact_pins(self):
        fixtures = Path(__file__).with_name("fixtures")
        for tag in ("CHARCOAL82D", "MIST55D"):
            fixture = json.loads((fixtures / (tag + ".json")).read_text())
            self.assertEqual(fixture["sample"], tag)
            for source in fixture["sources"].values():
                for key in ("blend", "recipe"):
                    self.assertEqual(Path(source[key]).name, source[key])
                    self.assertRegex(source[key + "_sha256"], r"^[a-f0-9]{64}$")
                    self.assertFalse((fixtures / source[key]).exists())
        self.assertNotEqual(
            json.loads((fixtures / "MIST55D.json").read_text())["mannequin"],
            json.loads((fixtures / "CHARCOAL82D.json").read_text())["mannequin"],
        )


if __name__ == "__main__":
    unittest.main()
