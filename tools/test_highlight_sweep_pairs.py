import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest

BLENDER = Path(__file__).resolve().parents[1] / "plugins" / "blender"
sys.path.insert(0, str(BLENDER))
from render_highlight_sweep import SWEEP, checked_pair, material_pair


class HighlightSweepPairs(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name)
        self.sample = "fixture"
        self.design = {"silhouette": {"s_end": 0.90}}
        self.base = {"specular_weight_override": 1.0, "specular_roughness_override": 0.32}

    def write(self, lane, recipe):
        (self.out / f"{self.sample}-{lane}.rsk.json").write_text(
            json.dumps(recipe), encoding="utf-8"
        )

    def test_each_lane_isolates_specular_weight(self):
        for lane, patch, width in SWEEP:
            with self.subTest(lane=lane):
                probe, control = material_pair(self.design, self.base, patch)
                self.write(lane, probe)
                self.write(f"{lane}-zero", control)
                capture = {"key_width_m": width, "samples": 128}
                captures = {lane: capture, f"{lane}-zero": capture.copy()}
                self.assertEqual(
                    checked_pair(self.out, self.sample, lane, captures), f"{lane}-zero"
                )
                for field, value in patch.items():
                    self.assertEqual(control["textile"][field], value)

    def test_baseline_zero_is_rejected_for_flat_and_rough_lanes(self):
        _, unrelated_zero = material_pair(self.design, self.base, {})
        for lane, patch, width in SWEEP:
            if lane not in {"flat", "rough"}:
                continue
            with self.subTest(lane=lane):
                probe, _ = material_pair(self.design, self.base, patch)
                self.write(lane, probe)
                self.write(f"{lane}-zero", unrelated_zero)
                capture = {"key_width_m": width, "samples": 128}
                with self.assertRaisesRegex(ValueError, "does not isolate"):
                    checked_pair(
                        self.out, self.sample, lane, {lane: capture, f"{lane}-zero": capture}
                    )

    def test_wide_zero_must_use_same_width(self):
        probe, control = material_pair(self.design, self.base, {})
        self.write("wide", probe)
        self.write("wide-zero", control)
        with self.assertRaisesRegex(ValueError, "mismatched capture settings"):
            checked_pair(
                self.out, self.sample, "wide",
                {"wide": {"key_width_m": 0.8}, "wide-zero": {"key_width_m": 0.14}},
            )

    def test_missing_control_never_falls_back(self):
        probe, _ = material_pair(self.design, self.base, {})
        self.write("base", probe)
        with self.assertRaisesRegex(ValueError, "missing or mismatched"):
            checked_pair(self.out, self.sample, "base", {"base": {"key_width_m": 0.14}})


if __name__ == "__main__":
    unittest.main()
