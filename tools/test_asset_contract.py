# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13"]
# ///
"""Negative controls for the reference report and tolerance policy."""

import unittest

from asset_contract import FIXTURE, compare, load, material_input
from jsonschema import ValidationError


class ContractTests(unittest.TestCase):
    def setUp(self):
        self.report = load(FIXTURE / "expected.json")
        self.point = self.report["samples"][0]

    def test_centimetres_mislabeled_as_metres(self):
        self.point["position_m"] = [x * 100 for x in self.point["position_m"]]
        with self.assertRaisesRegex(ValueError, "position_m"):
            compare(self.report)

    def test_mirrored_x(self):
        self.point["position_m"][0] *= -1
        with self.assertRaisesRegex(ValueError, "position_m"):
            compare(self.report)

    def test_unsupported_version(self):
        self.report["version"] = 2
        with self.assertRaises(ValidationError):
            compare(self.report)

    def test_no_silent_tangent_fallback(self):
        del self.point["tangent"]
        with self.assertRaises(ValidationError):
            compare(self.report)

    def test_changed_winding(self):
        self.report["index_crc32"] = "00000000"
        with self.assertRaisesRegex(ValueError, "index_crc32"):
            compare(self.report)

    def test_roundoff_and_quantization(self):
        self.point["position_m"][0] += 5e-6
        self.point["alpha8"] += 1
        compare(self.report)
        self.point["alpha8"] += 1
        with self.assertRaisesRegex(ValueError, "alpha8"):
            compare(self.report)

    def test_material_drift(self):
        self.report["material"]["absorption_k"] += 0.01
        with self.assertRaisesRegex(ValueError, "absorption_k"):
            compare(self.report)

    def test_lighting_is_not_material(self):
        recipe = load(FIXTURE / "black.rsk.json")
        expected = material_input(recipe)
        recipe["style"]["lighting"] = "high_key"
        self.assertEqual(material_input(recipe), expected)
        recipe["style"]["profile"] = "anime"
        self.assertNotEqual(material_input(recipe), expected)


if __name__ == "__main__":
    unittest.main()
