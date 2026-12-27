import math
import unittest

from skin_metrics import edge, summary, ue_probes


class UEProbeTests(unittest.TestCase):
    def setUp(self):
        self.thin_signal = 3 / 255
        self.labels = ("hole", "opaque", "20d", "20d-stretched", "100d", "100d-stretched")
        self.values = (1, 0, 0.6, 0.8, self.thin_signal, 0.15)
        self.inputs = [{"reference": [v] * 1001} for v in self.values[2:]]

    def log(self, substitutions=None):
        substitutions = substitutions or {}
        return "\n".join(
            f"REACHIN_UE69_LINEAR skin-{label}-{angle} n.v={mu} expected=0 actual=({rgb})"
            for label, value in zip(self.labels, self.values, strict=True)
            for angle, mu in ((0, 1), (60, 0.5))
            for rgb in [" ".join(map(str, substitutions.get((label, angle), [value] * 3)))]
        )

    def test_readback_matches_independent_reference(self):
        log = self.log()
        self.assertEqual(len(ue_probes(log, self.inputs)), 12)
        for bad in ("", log + "\n" + log, self.log({("20d", 60): [0.6, 0.9, 0.6]})):
            with self.assertRaises(ValueError):
                ue_probes(bad, self.inputs)

    def test_100d_cannot_collapse_to_opaque_at_either_angle(self):
        for angle in (0, 60):
            with self.subTest(angle=angle), self.assertRaisesRegex(ValueError, f"100d-{angle}"):
                ue_probes(self.log({("100d", angle): [self.thin_signal, 0, self.thin_signal]}), self.inputs)

    def test_opaque_control_cannot_have_a_100d_signal(self):
        with self.assertRaisesRegex(ValueError, "opaque-0"):
            ue_probes(self.log({("opaque", 0): [self.thin_signal] * 3}), self.inputs)

    def test_positive_probe_must_differ_from_same_angle_opaque(self):
        self.inputs[2]["reference"][500] = 0.001
        substitutions = {("100d", 60): [0.001] * 3, ("opaque", 60): [0.001] * 3}
        with self.assertRaisesRegex(ValueError, "not distinct from opaque: 100d-60"):
            ue_probes(self.log(substitutions), self.inputs)

    def test_nonfinite_gpu_value_and_invalid_reference_rejected(self):
        with self.assertRaisesRegex(ValueError, "100d-60"):
            ue_probes(self.log({("100d", 60): [math.nan] * 3}), self.inputs)
        self.inputs[2]["reference"][500] = -0.001
        with self.assertRaisesRegex(ValueError, "invalid UE transmission reference"):
            ue_probes(self.log(), self.inputs)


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
                    "light": l, "gap_mm": g, "skin": s,
                    "sample": "black_20d" if r < 2 else "opaque_100d",
                    "hoop": 1.5 if r % 2 else 1,
                    "axial": 1.25 if r % 2 else 1,
                    "regions": [
                        {
                            "region": n,
                            "band": b,
                            "accepted": 8,
                            "dim": 2,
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

    def test_complete_matrix_at_required_minimum(self):
        results, errors = summary(self.report)
        self.assertEqual(len(results), 1080)
        self.assertAlmostEqual(max(errors), 0.1)

    def test_single_sparse_region_fails_with_specific_diagnosis(self):
        self.report["cases"][0]["regions"][0]["accepted"] = 7
        with self.assertRaisesRegex(ValueError, r"1 required.+l0-g0-r0-s0/thigh/front=7"):
            summary(self.report)

    def test_single_observation_cannot_pass_the_full_matrix(self):
        for case in self.report["cases"]:
            for row in case["regions"]:
                row["dim"] += row["accepted"]
                row["accepted"] = 0
        self.report["cases"][0]["regions"][0]["accepted"] = 8
        with self.assertRaisesRegex(ValueError, "1079 required"):
            summary(self.report)

    def test_missing_rim_band_on_one_skin_fails(self):
        for case in self.report["cases"]:
            if case["skin"] == 2:
                for row in case["regions"]:
                    if row["band"] == "rim":
                        row["accepted"] = 0
        with self.assertRaisesRegex(ValueError, r"120 required.+l0-g0-r0-s2/thigh/rim=0"):
            summary(self.report)

    def test_counts_must_represent_pixels(self):
        row = self.report["cases"][0]["regions"][0]
        for field, value in (("accepted", 8.5), ("accepted", True), ("dim", -1)):
            with self.subTest(field=field, value=value):
                before = row[field]
                row[field] = value
                with self.assertRaisesRegex(ValueError, "invalid pixel counts"):
                    summary(self.report)
                row[field] = before

    def test_case_label_cannot_hide_missing_skin_or_material(self):
        case = self.report["cases"][0]
        for field, value in (("skin", 1), ("sample", "opaque_100d"), ("hoop", 1.5)):
            with self.subTest(field=field):
                before = case[field]
                case[field] = value
                with self.assertRaisesRegex(ValueError, "capture labels disagree"):
                    summary(self.report)
                case[field] = before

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
