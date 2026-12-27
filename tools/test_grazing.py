import math
import unittest

from grazing_fixture import ANGLES, SAMPLES, cases, key, reference
from measure_grazing import EXPECTED, gain_stats, lobes, read_ue


class GrazingTests(unittest.TestCase):
    def test_matrix(self):
        self.assertEqual(len(EXPECTED), 138)
        for axis in ("u", "v"):
            for name in SAMPLES:
                for angle in ANGLES:
                    self.assertIn(key((name, axis, angle, 30, 1)), EXPECTED)

    def test_partition_and_stretch(self):
        for angle in ANGLES:
            for name in SAMPLES:
                r = reference(name, angle)
                if name != "invalid":
                    self.assertAlmostEqual(r["hole"] + r["fiber"], r["gain"])
                self.assertAlmostEqual(r["gain"] ** 2, reference(name, angle, 2)["gain"])
            self.assertEqual(reference("hole", angle)["gain"], 1)
            self.assertEqual(reference("opaque", angle)["gain"], 0)
            self.assertAlmostEqual(reference("invalid", angle)["gain"], 200 / 255)
            self.assertAlmostEqual(reference("100d", angle)["gain"], 3 / 255)
            self.assertGreater(
                reference("20d-stretched", angle)["gain"], reference("20d", angle)["gain"]
            )

    def test_double_attenuation_and_nonfinite_fail(self):
        t = reference("20d", 75)["gain"]
        for bad in (t * t, math.nan, math.inf):
            with self.assertRaises(ValueError):
                gain_stats([[t] * 3, [t, bad, t]], t, "cycles", "test")

    def test_direction_reversal_fails(self):
        def profile(reverse):
            result = {}
            for c in cases():
                _, axis, v, l, _ = c
                width = 22 if (axis == "u") != reverse else 11
                result[key(c)] = {"direct_glossy_over_gray": math.exp(-(((v + l) / width) ** 2))}
            return result

        self.assertEqual(len(lobes(profile(False))), 4)
        with self.assertRaises(ValueError):
            lobes(profile(True))

    def test_ue_requires_complete_unique_angles(self):
        log = "\n".join(
            f"REACHIN_UE69_LINEAR grazing-{n}-{v} n.v={math.cos(math.radians(v))} expected=0 actual=(0 0 0)"
            for n in SAMPLES
            for v in ANGLES
        )
        self.assertEqual(len(read_ue(log)), 45)
        for bad in ("", log + "\n" + log, log.replace("n.v=1.0", "n.v=0.5")):
            with self.assertRaises(ValueError):
                read_ue(bad)
