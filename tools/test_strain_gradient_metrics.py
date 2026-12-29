import unittest
import struct
import tempfile
from pathlib import Path

import numpy as np

from strain_gradient_metrics import (
    BANDS, REGIONS_M, closure_capture_identity, closure_exr_note, closure_frame_note, closure_measurements, isolated_gradient_proof,
    direct_visibility, face_metrics, independent_seeds, region_id,
    relative_metrics, roi_masks, sample_repeat_u_clamp_v, summary,
)


class StrainGradientMetricsTests(unittest.TestCase):
    def test_local_stretch_and_shear(self):
        points = [[[0, 0, 0], [2, 0, 0], [0, 3, 0]]]
        new = [[[0, 0, 0], [4, 0, 0], [3, 4, 0]]]
        uv = [[[0.99, 0], [1.99, 0], [0.99, 1]]]
        a, b = (face_metrics(p, uv, [2, 3]) for p in (points, new))
        np.testing.assert_allclose(a[0], [1, 1, 1, 0])
        np.testing.assert_allclose(relative_metrics(a, b)[0], [2, 5 / 3, 8 / 3, 3 / 5])
        with self.assertRaisesRegex(ValueError, "UV"):
            face_metrics(points, [[[0, 0], [1, 0], [2, 0]]], [1, 1])
        with self.assertRaisesRegex(ValueError, "evaluated"):
            face_metrics(np.zeros((1, 3, 3)), uv, [1, 1])

    def test_texture_conventions(self):
        image = np.array([[[1], [3]], [[5], [7]]])
        uvs = [[0.25, -3], [0.25, 2], [1.25, 0.25], [0.0, 0.25],
               [1.0, 0.25], [0.75, 0.50], [-0.25, 0.75]]
        np.testing.assert_allclose(sample_repeat_u_clamp_v(image, uvs).ravel(),
                                   [1, 5, 1, 2, 2, 5, 7])

    def test_known_visibility_and_fallback(self):
        r = [[0, 0, 0], [0, 0, 1], [0.6, 0.3, 0.1],
             [0.6, 0.3, 0.1], [0.25, 0.75, 0]]
        t, invalid = direct_visibility(r, np.array([0, 1, 0.4, 0.4, 0.125]),
                                       np.array([1, 1, 1, 0.5, 0.2]), 1, 0.1)
        np.testing.assert_allclose(t, [1, 0, 0.60, 0.45, 0.875])
        np.testing.assert_array_equal(invalid, [False, False, False, False, True])

    def test_all_cohorts_required(self):
        region = np.repeat(np.arange(1, len(REGIONS_M) + 1), len(BANDS))
        mu = np.tile([0.9, 0.7, 0.4], len(REGIONS_M))
        valid = np.ones(region.shape, bool)
        self.assertEqual(len(list(roi_masks(region, valid, mu, min_pixels=1))), 15)
        valid[-1] = False
        with self.assertRaisesRegex(ValueError, "instep/rim"):
            list(roi_masks(region, valid, mu, min_pixels=1))
        with self.assertRaises(ValueError):
            summary(np.array([float("nan")]))

    def test_distinct_seeds_need_nontrivial_raw_noise(self):
        first = np.ones((100, 3), np.float32) * 0.5
        repeat = first.copy()
        with self.assertRaisesRegex(ValueError, "duplicated"):
            independent_seeds(first, repeat)
        repeat[1, 0] += 0.1
        with self.assertRaisesRegex(ValueError, "duplicated"):
            independent_seeds(first, repeat)
        repeat[10:20, :] -= 0.002
        self.assertEqual(independent_seeds(first, repeat)["count"], 11)

    def test_neutral_regions_and_instep_exclusion(self):
        self.assertEqual([region_id([0.1, -0.09, z]) for z in (0.62, 0.48, 0.30, 0.14, 0.09)],
                         [1, 2, 3, 4, 5])
        self.assertEqual(region_id([0.1, -0.04, 0.09]), 0)


    def test_closure_residual_is_not_direct_error(self):
        analytic = {"legacy": np.full(20, 0.06), "refreshed": np.full(20, 0.08)}
        pore = {k: np.broadcast_to(x[None, :, None], (2, len(x), 3)).copy() for k, x in analytic.items()}
        full = {k: x + 0.08 for k, x in pore.items()}
        result = closure_measurements(analytic, full, pore)
        self.assertEqual(result["states"]["legacy"]["isolated_status"], "within_engineering_tolerance")
        self.assertEqual(result["isolated_material_delta_status"], "within_engineering_tolerance")
        np.testing.assert_allclose(result["states"]["legacy"]["full_minus_isolated_rgb"][0]["mean"], [0.08] * 3)
        np.testing.assert_allclose(result["isolated_material_delta_rgb"][1]["mean"], [0.02] * 3)
        pore["refreshed"] = pore["refreshed"] + 0.04
        result = closure_measurements(analytic, full, pore)
        self.assertEqual(result["states"]["refreshed"]["isolated_status"], "unresolved")
        self.assertEqual(result["isolated_material_delta_status"], "unresolved")

    def test_closure_inputs_reject_bad_states_and_nonfinite(self):
        model = {"legacy": np.full(20, .2), "refreshed": np.full(20, .3)}
        data = {k: np.full((2, 20, 3), .5) for k in model}
        with self.assertRaisesRegex(ValueError, "missing"):
            closure_measurements(model, data, {"legacy": data["legacy"]})
        altered = {**data, "legacy": np.full((2, 19, 3), .5)}
        with self.assertRaisesRegex(ValueError, "malformed"):
            closure_measurements(model, data, altered)
        altered["legacy"] = np.full((2, 20, 3), np.nan)
        with self.assertRaisesRegex(ValueError, "malformed"):
            closure_measurements(model, data, altered)

    def test_closure_frame_role_binds_source_and_note(self):
        mask = np.zeros((2, 3), bool)
        args = ("a" * 64, "b" * 64, "c" * 64, {"pose": 1}, {"camera": [1, 2, 3]})
        source = closure_capture_identity(*args, mask)
        mask[1, 2] = True
        self.assertNotEqual(source, closure_capture_identity(*args, mask))
        note = closure_frame_note(source, "whole_leg", 4, "isolated_alpha", "legacy", "white")
        for wrong in (("direct", "legacy", "white"), ("isolated_alpha", "refreshed", "white"),
                      ("isolated_alpha", "legacy", "black")):
            self.assertNotEqual(note, closure_frame_note(source, "whole_leg", 4, *wrong))
        with self.assertRaises(ValueError):
            closure_frame_note(source, "fake", 4, "isolated_alpha", "legacy", "white")
        encoded = note.encode()
        header = b"\x76\x2f\x31\x01" + struct.pack("<I", 2)
        attr = b"Note\x00string\x00" + struct.pack("<I", len(encoded)) + encoded
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "frame.exr"
            path.write_bytes(header + attr + b"\x00")
            self.assertEqual(closure_exr_note(path), note)
            for invalid in (header + b"\x00", header + attr + attr + b"\x00", header + attr[:-1]):
                path.write_bytes(invalid)
                with self.assertRaises(ValueError):
                    closure_exr_note(path)


    def test_gradient_resolution_is_from_isolated_seeds_not_full_camera(self):
        def row(region, effect):
            return {"region": region, "view": "front", "material_delta_status": "unresolved_small_difference",
                    "measured_material_delta_rgb": {"mean": [-0.2] * 3},
                    "closure_isolation": {"analytic_material_delta": effect,
                                          "isolated_material_delta_status": "within_engineering_tolerance",
                                          "isolated_material_delta_rgb": [{"mean": [effect] * 3}, {"mean": [effect] * 3}]}}
        rows = [row("calf", .015), row("ankle", .012), row("thigh", .001)]
        proof = isolated_gradient_proof(rows)
        self.assertEqual(proof["resolved_regions"], ["ankle", "calf"])
        self.assertEqual(proof["resolved_cohorts"], ["ankle/front", "calf/front"])
        with self.assertRaisesRegex(ValueError, "no resolved isolated"):
            isolated_gradient_proof([row("calf", .015), row("ankle", .001)])


if __name__ == "__main__":
    unittest.main()
