"""Synthetic controls for the analytic backing diagnostic. No camera data."""
import copy
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import check_image_observations as contract
import observation_handoff as bridge


class HandoffTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.root = Path(tmp.name)
        cls.path = contract.make_synthetic(cls.root / "base")
        cls.info = contract.read_json(cls.path)
        cls.report = contract.validate(cls.path)

    def cli(self, path, out, *args):
        return subprocess.run([sys.executable, "-B", bridge.__file__, "--manifest", path,
                               "--out", out, *args], text=True, capture_output=True)

    def test_default_and_no_overwrite(self):
        out = self.root / "result.json"
        run = self.cli(self.path, out)
        self.assertEqual(run.returncode, 0, run.stderr)
        result = contract.read_json(out)
        self.assertEqual(result["groups"], {"front": "train", "raking": "holdout"})
        self.assertEqual(len(result["rows"]), 8)
        self.assertAlmostEqual(result["train_backing_gain"], .23)
        self.assertLess(result["holdout_mae"], 1e-12)
        for row in result["rows"]:
            self.assertEqual(row["split"], result["groups"][row["group"]])
            self.assertEqual(set(row["capture_ids"]), set(contract.ROLES))
            for v in row["bare_delta_rgb"]:
                self.assertAlmostEqual(v, .6)
        self.assertEqual(result["recipe_fit"], "rejected")
        self.assertIsNone(result["transmittance"])
        self.assertEqual(result["physical_calibration"], "not_performed")
        saved = out.read_bytes()
        self.assertNotEqual(self.cli(self.path, out).returncode, 0)
        self.assertEqual(saved, out.read_bytes())

    def test_holdout_does_not_move_estimate(self):
        for name, gain in [("matched", .317), ("shifted", .481)]:
            path = contract.make_synthetic(self.root / name, paired_gains=(.317, gain))
            out = self.root / (name + ".json")
            run = self.cli(path, out, "--control-gains", ".317", str(gain))
            self.assertEqual(run.returncode, 0, run.stderr)
            result = contract.read_json(out)
            self.assertAlmostEqual(result["train_backing_gain"], .317)
            self.assertLess(result["train_mae"], 1e-12)
            self.assertAlmostEqual(result["holdout_mae"], gain - .317)

    def test_cross_group_image_collision_refuses_handoff(self):
        gains = (.035, .23)
        path = contract.make_synthetic(self.root / "collision", paired_gains=gains)
        raw = {obs["capture_id"]: obs["domains"]["linear"]["file"]
               for obs in contract.read_json(path)["observations"]}
        front = raw["CHARCOAL82D:front:r0:sample_white"]
        raking = raw["CHARCOAL82D:raking:r0:sample_black"]
        self.assertNotEqual(front["path"], raking["path"])
        self.assertEqual((path.parent / front["path"]).read_bytes(),
                         (path.parent / raking["path"]).read_bytes())
        with self.assertRaisesRegex(ValueError, "image bytes reused across holdout-axis groups"):
            bridge.handoff(path, gains)
        out = self.root / "collision.json"
        run = self.cli(path, out, "--control-gains", ".035", ".23")
        self.assertEqual(run.returncode, 1)
        self.assertEqual(run.stdout, "")
        self.assertFalse(out.exists())

    def test_source_pin_precedes_attachment_access(self):
        for field in ("photometry", "skin", "roi", "group", "clipped", "origin", "role"):
            with self.subTest(field=field):
                info = copy.deepcopy(self.info)
                obs = next(o for o in info["observations"] if o["role"] == "sample_white")
                if field in ("photometry", "skin"):
                    obs["condition"][field] = contract.unknown("synthetic control")
                elif field == "roi":
                    obs["rois"][0]["registration"]["value"]["residual_px"] = .8
                elif field == "group":
                    obs["split"] = "holdout"
                elif field == "clipped":
                    obs["domains"]["linear"]["sensor_clipped"] = True
                elif field == "origin":
                    info["origin"].update(kind="authorized_local", redistributable=False)
                else:
                    obs["role"] = "bare_white"
                path = self.path.with_name(field + ".json")
                contract.write_new(path, info)
                with patch.object(contract.Dataset, "resolve", side_effect=AssertionError("read")):
                    with self.assertRaisesRegex(ValueError, "pinned analytic"):
                        contract.validate(path, expected_synthetic_sha256=self.report["manifest_sha256"])

    def test_actual_input_bytes_required(self):
        path = contract.make_synthetic(self.root / "tampered")
        obs = next(o for o in self.info["observations"] if o["role"] == "sample_white")
        raw = path.parent / obs["domains"]["linear"]["file"]["path"]
        raw.write_bytes(raw.read_bytes() + b" ")
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            bridge.handoff(path, (.23, .23))

    def test_reject_unqualified_reports(self):
        for key, value in (("evidence", "authorized_local_exr_crop_verified"),
                           ("evidence", "authorized_local_declared_adapter_pixels_not_decoded"),
                           ("holdout_status", "no_holdout")):
            with self.assertRaises(ValueError):
                bridge.estimate({**self.report, key: value}, self.info["observations"])
        bad = copy.deepcopy(self.report)
        next(iter(bad["matched_backing_inputs"].values()))["status"] = "blocked"
        with self.assertRaises(ValueError):
            bridge.estimate(bad, self.info["observations"])

    def test_gain_uses_crop_values_not_identity(self):
        modified = copy.deepcopy(self.report)
        for row in self.info["observations"]:
            if row["role"] == "sample_white" and row["split"] == "train":
                for roi in modified["observations"][row["capture_id"]]["rois"].values():
                    roi["linear_metrics"]["mean_rgb"][0] += .09
        result = bridge.estimate(modified, self.info["observations"])
        self.assertAlmostEqual(result["train_backing_gain"], .26)
        self.assertAlmostEqual(result["train_mae"], .04)
        self.assertAlmostEqual(result["holdout_mae"], .03)
