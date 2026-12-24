import json
import tempfile
import unittest
from pathlib import Path

import calibrate
import numpy as np


class CalibrationTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)

    def test_holdout_is_excluded_before_interpolation(self):
        up = np.linspace(10, 20, 98)
        length = np.tile(np.r_[up, up[-2:0:-1]], 5)
        length = np.append(length, 10)
        data = np.column_stack([np.arange(len(length)), length, length.copy()])
        report, fit = calibrate.force_test(data)
        self.assertEqual(report["test_length_mm"], [14, 16])
        self.assertTrue(np.isnan(fit[fit[:, -1] == 0, 2:6]).all())
        data[(length > 14) & (length < 16), 2] += 100
        data[4 * 194 + 1 :, 2] += 10
        changed, other = calibrate.force_test(data)
        np.testing.assert_array_equal(fit, other)
        self.assertEqual(report["tension_model"]["springs"], changed["tension_model"]["springs"])
        for branch in changed["metrics"].values():
            self.assertAlmostEqual(branch["directional"]["mae_N"], 110)

    def test_recover_sliding_spring_and_preserve_prefix(self):
        x = np.array([10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 19.0, 18.0, 16.0, 14.0, 12.0, 10.0])
        force = np.array([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 4.0, 3.0, 1.0, 0.0, 0.0, 0.0])
        _, elastic, predicted = calibrate.fit_tension(x, force, len(x), 10.0, 20.0, 14.0, 16.0)
        np.testing.assert_allclose(predicted, force, atol=1e-9)
        self.assertGreater(np.max(abs(elastic - force)), 0.5)
        _, _, extended = calibrate.fit_tension(
            np.r_[x, 20.0, 10.0], np.r_[force, 0.0, 0.0], len(x), 10.0, 20.0, 14.0, 16.0
        )
        np.testing.assert_allclose(extended[: len(x)], predicted, atol=1e-9)

    def test_wrong_version(self):
        (self.folder / next(iter(calibrate.FILES))).write_bytes(b"wrong")
        with self.assertRaisesRegex(ValueError, "Wrong version"):
            calibrate.check_source(self.folder)

    def test_linear_optics(self):
        meta = dict.fromkeys(
            [
                "source",
                "license",
                "orientation",
                "device",
                "conditioning",
                "instrument_uncertainty",
                "yarn_spec",
            ]
        )
        meta.update(kind="synthetic", sample_id="test")
        (self.folder / "sample.json").write_text(json.dumps(meta))
        (self.folder / "angles.csv").write_text(
            "angle_deg,fabric,blank,reflection\n30,f.npy,b.npy,f.npy\n0,f.npy,b.npy,\n"
        )
        np.save(self.folder / "f.npy", np.ones((3, 4, 3)) / 4)
        np.save(self.folder / "b.npy", np.ones((3, 4)))
        a, b = calibrate.optics(self.folder, self.folder)["observations"]
        self.assertEqual(a["angle_deg"], 0)
        self.assertAlmostEqual(a["transmission"], 0.25)
        self.assertAlmostEqual(a["delta_mean"], -0.75)
        self.assertAlmostEqual(b["reflected_p99"], 0.25)
        np.save(self.folder / "b.npy", np.zeros((3, 4)))
        with self.assertRaisesRegex(ValueError, "blank exposure"):
            calibrate.optics(self.folder, self.folder)

    def test_invalid_images(self):
        path = self.folder / "image.npy"
        for image in (np.ones((2, 3), dtype=np.uint8), np.array([[np.nan]]), np.ones(3)):
            np.save(path, image)
            with self.assertRaises(ValueError):
                calibrate.luminance(path)
