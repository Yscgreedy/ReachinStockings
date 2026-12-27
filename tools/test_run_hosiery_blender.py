# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13", "numpy>=1.26,<3", "OpenEXR>=3.3,<4"]
# ///
"""Small real EXR fixtures and failure controls. No host pass implied."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

import numpy as np
import OpenEXR
from PIL import Image

import run_hosiery_blender as runner


class BindTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.data = runner.contract.load()
        self.inputs = self.data["inputs"]
        self.inputs["camera"]["resolution_px"] = [3, 2]
        self.worker = dict(version="5.3.0", body="test", samples=16, device="CPU",
                           frames=[dict(stem=s, seconds=1) for _, _, s in runner.schedule(self.inputs)])

    def measure(self):
        (self.folder / "worker.json").write_text(json.dumps(self.worker), encoding="utf8")
        return runner.measure(self.folder, self.inputs, "test", 16)

    def exr(self, stem, value, dtype=np.float32):
        path = self.folder / (stem + ".exr")
        rgb = np.full((2, 3, 3), value, dtype=dtype)
        OpenEXR.File({}, {"RGB": rgb}).write(str(path))
        return path

    def test_display_clamp_and_srgb(self):
        x = np.array([-1., 0., 0.003, 0.18, 1., 2.])
        self.assertEqual(runner.display(x).tolist(), [0, 0, 10, 118, 255, 255])

    def test_exr_precision_resolution_and_invalid_values(self):
        for value, dtype, size in [(1., np.float16, [3, 2]), (0., np.float32, [3, 2]),
                                   (np.nan, np.float32, [3, 2]), (1., np.float32, [2, 3])]:
            path = self.exr("bad", value, dtype)
            with self.assertRaises(ValueError):
                runner.read_rgb(path, size)

    def test_independent_holdout_and_png(self):
        for frame, value in zip(self.worker["frames"], [.18, .36, .09, 1., .75, .5]):
            self.exr(frame["stem"], value)
        frames = self.measure()
        self.assertEqual([r["split"] for r in frames], ["development"] * 3 + ["holdout"] * 3)
        self.assertAlmostEqual(frames[1]["relative_l1_y"], 1.)
        self.assertAlmostEqual(frames[3]["mae_y"], 0.)
        self.assertAlmostEqual(frames[4]["relative_l1_y"], .25)
        with Image.open(self.folder / "front-23101.png") as png:
            self.assertEqual(png.getpixel((0, 0)), (118, 118, 118))

    def test_skip_and_wrong_version(self):
        self.worker["version"] = "4.3.2"
        with self.assertRaisesRegex(ValueError, "configuration"):
            self.measure()
        self.worker["version"] = "5.3.0"
        self.worker["frames"].pop()
        with self.assertRaisesRegex(ValueError, "missing"):
            self.measure()

    def test_timeout_is_failed(self):
        case = runner.cpu.plan(self.data)[1]
        args = SimpleNamespace(out=self.folder, blender="blender", spp=16, timeout=1,
                               cpu_report=self.folder / "report.json")
        with patch.object(runner, "verify_source", return_value=self.folder), \
                patch.object(subprocess, "run", side_effect=subprocess.TimeoutExpired("blender", 1)):
            row = runner.render(self.data, case, args)
        self.assertEqual(row["failure"]["stage"], "timeout")
        self.assertEqual(row["actual_status"], "failed")
        self.assertEqual(row["frames"], [])

    def test_plan_and_preview_cannot_render(self):
        for definition in runner.cpu.plan(self.data):
            with self.assertRaisesRegex(ValueError, "observed neutral"):
                runner.verify_source(self.data, runner.cpu.initial_case(definition), self.folder)


if __name__ == "__main__":
    unittest.main()
