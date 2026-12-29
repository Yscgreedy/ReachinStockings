import unittest

import numpy as np

from strain_gradient_metrics import (
    BANDS, REGIONS_M, direct_visibility, face_metrics, independent_seeds, region_id,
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


if __name__ == "__main__":
    unittest.main()
