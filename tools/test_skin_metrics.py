import math
import unittest

from skin_metrics import edge, summary, ue_probes


class UEProbeTests(unittest.TestCase):
    def test_readback_matches_independent_reference(self):
        inputs = [{"reference": [v] * 1001} for v in (0.6, 0.8, 0.01, 0.15)]
        log = "\n".join(
            f"REACHIN_UE69_LINEAR skin-{label}-{angle} n.v={mu} expected=0 actual=({v} {v} {v})"
            for label, v in zip(
                ("hole", "opaque", "20d", "20d-stretched", "100d", "100d-stretched"),
                (1, 0, 0.6, 0.8, 0.01, 0.15),
                strict=True,
            )
            for angle, mu in ((0, 1), (60, 0.5))
        )
        self.assertEqual(len(ue_probes(log, inputs)), 12)
        for bad in ("", log + "\n" + log, log.replace("0.6 0.6 0.6", "0.6 0.9 0.6")):
            with self.assertRaises(ValueError):
                ue_probes(bad, inputs)


class EdgeTests(unittest.TestCase):
    def test_center_and_width(self):
        profile = [1.0] * 20 + [0.9, 0.7, 0.5, 0.3, 0.1] + [0.0] * 20
        self.assertAlmostEqual(edge(profile, 0.25)["center_mm"], 0.0)
        self.assertAlmostEqual(edge(profile, 0.25)["blur_10_90_mm"], 1.0)

    def test_missing_or_reversed_transition(self):
        self.assertIsNone(edge([1.0] * 50, 0.1))
        self.assertIsNone(edge([0.0] * 25 + [1.0] * 25, 0.1))

    def test_invalid_signal(self):
        for values, step in (([math.nan] * 50, 0.1), ([0.0] * 50, 0.0), ([0.0], 0.1)):
            with self.assertRaises(ValueError):
                edge(values, step)


class ReportTests(unittest.TestCase):
    def setUp(self):
        self.report = {
            "cases": [
                {
                    "key": f"l{l}-g{g}-r{r}-s{s}",
                    "regions": [
                        {
                            "region": n,
                            "band": b,
                            "accepted": 8,
                            "reference": 0.5,
                            "transmission_rgb": [0.5, 0.6, 0.5],
                        }
                        for n in ("thigh", "knee", "calf", "ankle", "instep")
                        for b in ("front", "middle", "rim")
                    ],
                }
                for l in range(2)
                for g in (0, 1, 4)
                for r in range(4)
                for s in range(3)
            ]
        }

    def test_sparse_region_excluded(self):
        self.report["cases"][0]["regions"][0]["accepted"] = 7
        results, errors = summary(self.report)
        self.assertEqual(len(results), 1079)
        self.assertAlmostEqual(max(errors), 0.1)

    def test_duplicate_case(self):
        self.report["cases"][-1] = self.report["cases"][0]
        with self.assertRaises(ValueError):
            summary(self.report)

    def test_missing_region(self):
        self.report["cases"][0]["regions"].pop()
        with self.assertRaises(ValueError):
            summary(self.report)

    def test_nonfinite_transmission(self):
        self.report["cases"][0]["regions"][0]["transmission_rgb"][2] = math.inf
        with self.assertRaises(ValueError):
            summary(self.report)
