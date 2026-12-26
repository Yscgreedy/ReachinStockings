"""Negative controls for the frozen sample inputs."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from check_hosiery_samples import load, unique_fields, validate


class SampleTests(unittest.TestCase):
    def setUp(self):
        self.data = load()
        self.scene = self.data["inputs"]
        self.samples = self.data["samples"]

    def test_frozen_inputs_resolve(self):
        validate(self.data)

    def test_duplicate_field(self):
        with self.assertRaisesRegex(ValueError, "duplicate"):
            json.loads('{"unit":"D","unit":"tex"}', object_pairs_hook=unique_fields)

    def test_bad_unit(self):
        self.samples["white_rib"]["fabric"]["ground"]["unit"] = "D"
        with self.assertRaisesRegex(ValueError, "unit"):
            validate(self.data)

    def test_body_reference(self):
        self.scene["bodies"][1] = "unavailable"
        with self.assertRaisesRegex(ValueError, "bodies"):
            validate(self.data)

    def test_missing_and_changed_asset(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            with self.assertRaisesRegex(ValueError, "missing asset"):
                validate(self.data, root)
            for asset in self.data["assets"].values():
                path = root / asset["path"]
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"wrong asset")
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                validate(self.data, root)

    def test_partial_cycle(self):
        self.samples["terry_sport"]["states"].pop()
        with self.assertRaisesRegex(ValueError, "incomplete cycle"):
            validate(self.data)

    def test_unrestored_cuff(self):
        self.samples["white_rib"]["states"][-1]["cuff_height_mm"] = 120
        with self.assertRaisesRegex(ValueError, "recovery"):
            validate(self.data)

    def test_missing_required_field(self):
        del self.samples["opaque_100d"]["patch"]["industrial"]
        with self.assertRaisesRegex(ValueError, "industrial"):
            validate(self.data)

    def test_source_confusion(self):
        self.samples["black_20d"]["source"] = "measured"
        with self.assertRaisesRegex(ValueError, "nominal"):
            validate(self.data)

    def test_recolored_fallback(self):
        self.samples["white_rib"]["recipe"] = "black"
        with self.assertRaisesRegex(ValueError, "fallback"):
            validate(self.data)

    def test_unimplemented_capability(self):
        self.samples["terry_sport"]["expected_status"]["geometry"] = "supported"
        with self.assertRaisesRegex(ValueError, "unsupported"):
            validate(self.data)

    def test_no_holdout(self):
        self.scene["lighting"]["groups"][1]["split"] = "development"
        with self.assertRaisesRegex(ValueError, "reserve"):
            validate(self.data)

    def test_alias_of_development_light(self):
        groups = self.scene["lighting"]["groups"]
        groups[1]["position_m"] = groups[0]["position_m"]
        with self.assertRaisesRegex(ValueError, "leaks"):
            validate(self.data)

    def test_seed_leak(self):
        self.scene["lighting"]["groups"][0]["repeat_seeds"] = [23101]
        with self.assertRaisesRegex(ValueError, "shared"):
            validate(self.data)

    def test_unversioned_camera_change(self):
        self.scene["camera"]["horizontal_width_m"] = 1
        with self.assertRaisesRegex(ValueError, "drift"):
            validate(self.data)


if __name__ == "__main__":
    unittest.main()
