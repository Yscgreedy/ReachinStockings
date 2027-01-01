"""Synthetic registration checks; no Blender capture is implied."""

import json
import unittest

import numpy as np

from strain_face_response import face_response
from strain_gradient_metrics import direct_visibility, face_metrics, relative_metrics, roi_masks


class FaceResponseTests(unittest.TestCase):
    def setUp(self):
        uv = np.array([[[0, 0], [1, 0], [0, 1]]] * 2)
        neutral = np.pad(uv.astype(float), ((0, 0), (0, 0), (0, 1)))
        posed = neutral.copy()
        posed[:, 2, 1] = [0.9, 1.1]
        self.relative = relative_metrics(*(face_metrics(p, uv, (1, 1)) for p in (neutral, posed)))
        self.face = np.array([1, 0, 1, 0, 1, 0])
        self.mu = np.array([1., .9, .8, .9, .9, .9])
        self.optics = {}
        for state, coverage, invalid in [
                ("legacy", [.4] * 6, 3), ("refreshed", [.3, .5, .2, .3, .4, .2], 4)]:
            rgb = np.zeros((6, 3))
            rgb[:, 0] = coverage
            rgb[invalid, 1] = 1
            pred, fallback = direct_visibility(rgb, np.ones(6), self.mu, 1, .1)
            self.optics[state] = rgb, np.ones(6), pred, fallback
        signal = np.arange(18).reshape(6, 3) / 100
        signal[1] += .2
        self.frames = [dict(legacy=np.full((6, 3), .1), refreshed=signal + .1 + offset)
                       for offset in (0, .02)]

    def row(self, keep):
        return face_response("whole_leg", "calf", "front", np.array(keep), self.face,
                             self.relative, self.mu, self.optics, self.frames, self.frames[::-1])

    def test_pair_before_reducing_noncontiguous_faces(self):
        row = json.loads(json.dumps(self.row([0, 1, 2, 3, 4]), allow_nan=False))
        self.assertEqual(row["fallback_excluded"], 2)
        a, b = row["faces"]
        self.assertEqual([(x["source_face"], x["pixels"]) for x in (a, b)], [(0, 1), (1, 2)])
        np.testing.assert_allclose(a["relative_metric"], [1, .9, .9, 0])
        np.testing.assert_allclose(b["relative_metric"], [1, 1.1, 1.1, 0])
        np.testing.assert_allclose(b["mean_coverage_r"], [.4, .25])
        self.assertAlmostEqual(b["mean_view_deg"], np.degrees(np.arccos(.8)) / 2)
        self.assertAlmostEqual(b["delta_first_hit"], .15)
        self.assertAlmostEqual(a["delta_first_hit"], -.1)
        np.testing.assert_allclose(a["delta_full_camera_rgb"][0], [.23, .24, .25])
        np.testing.assert_allclose(b["delta_full_camera_rgb"], [[.03, .04, .05], [.05, .06, .07]])
        np.testing.assert_allclose(b["delta_isolated_rgb"], b["delta_full_camera_rgb"][::-1])

    def test_fallback_only(self):
        row = self.row([3, 4])
        self.assertEqual(row["status"], "unobservable")
        self.assertEqual(row["faces"], [])

    def test_reject_missing_face_and_nonfinite_gain(self):
        self.face[0] = -1
        with self.assertRaises(ValueError):
            self.row([0])
        self.frames[1]["refreshed"][1, 0] = np.nan
        with self.assertRaises(ValueError):
            self.row([1])

    def test_roi_bands_keep_same_face_separate(self):
        groups = roi_masks(np.array([2]*3 + [3]*3), np.ones(6, bool),
                           np.tile([.8, .55, .12], 2), min_pixels=1,
                           required_regions=("knee", "calf"))
        rows = [face_response("whole_leg", name, band, np.flatnonzero(sel), self.face,
                              self.relative, np.tile([.8, .55, .12], 2), self.optics,
                              self.frames, self.frames) for name, band, sel in groups]
        self.assertEqual(len(rows), 6)
        self.assertEqual([r["status"] for r in rows], ["observed"]*3 + ["unobservable"]*2 + ["observed"])
        self.assertEqual(rows[-1]["region"], "calf")
        self.assertEqual(rows[-1]["band"], "rim")
