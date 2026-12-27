import math
import tempfile
import unittest
from pathlib import Path

from grazing_fixture import ANGLES, SAMPLES, cases, fixture, key, reference
from measure_grazing import EXPECTED, LIMITS, compare, gain_stats, lobes, read_capture, read_ue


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
                gain_stats([[t] * 3, [t, bad, t]], t, "cycles", "test", name="20d")

    def test_static_signals_survive_all_five_angle_gates(self):
        opaque = [[0] * 3, [0.001] * 3]
        for host in LIMITS:
            for name in ("100d", "100d-stretched"):
                for angle in ANGLES:
                    with self.subTest(host=host, name=name, angle=angle):
                        gain = reference(name, angle)["gain"]
                        result = gain_stats([[gain] * 3] * 2, gain, host, str(angle),
                                            name=name, opaque_samples=opaque)
                        self.assertAlmostEqual(result["min_contrast_over_matched_opaque"], gain - 0.001)
                        for lost in ([[0] * 3] * 2, [[gain] * 3, [gain, 0, gain]]):
                            with self.assertRaisesRegex(ValueError, "gain mismatch"):
                                gain_stats(lost, gain, host, str(angle),
                                           name=name, opaque_samples=opaque)

    def test_opaque_must_be_measured_and_bounded_per_run_and_channel(self):
        gain = reference("100d", 85)["gain"]
        for opaque in (None, [[0] * 3], [[0] * 3, [0, math.nan, 0]],
                       [[0] * 3, [0, math.inf, 0]], [[0] * 3, [0, 0.0021, 0]]):
            with self.subTest(opaque=opaque), self.assertRaisesRegex(ValueError, "matched opaque"):
                gain_stats([[gain] * 3] * 2, gain, "cycles", "85",
                           name="100d", opaque_samples=opaque)
        with self.assertRaisesRegex(ValueError, "gain mismatch"):
            gain_stats([[0] * 3, [0.0021, 0, 0]], 0, "ue_function", "85", name="opaque")

    def test_positive_gain_can_fail_the_differential_gate(self):
        # A synthetic lower reference independently exercises the differential,
        # rather than only failing the absolute gate of the actual 100D fixture.
        with self.assertRaisesRegex(ValueError, "indistinguishable"):
            gain_stats([[0.001] * 3] * 2, 0.001, "cycles", "probe", name="100d",
                       opaque_samples=[[0] * 3, [0, 0.001, 0]])

    def test_full_85_residual_remains_absolute_only(self):
        gain = reference("full", 85)["gain"]
        self.assertGreater(gain, 0)
        self.assertLess(gain, 0.001)
        for host in LIMITS:
            self.assertAlmostEqual(
                gain_stats([[0] * 3] * 2, gain, host, "full-85", name="full")["max_error"], gain
            )

    def test_join_uses_the_opaque_of_the_same_view_axis_and_run(self):
        scene, digest = fixture()

        def packet(host, seed):
            rows = {}
            for label, (name, axis, view, light, layers) in EXPECTED.items():
                def position(role, angle):
                    rad = math.radians(angle)
                    distance = scene[f"{role}_distance_m"]
                    horizontal = distance * math.sin(rad)
                    xy = [horizontal, 0] if axis == "u" else [0, horizontal]
                    return [*xy, distance * math.cos(rad)]

                gain = reference(name, view, layers)["gain"]
                dark = 0.001 if seed == 2 and axis == "v" and view == 85 and name == "opaque" else 0
                rows[label] = {
                    "bare_black": [0] * 3,
                    "bare_white": [1] * 3,
                    "black": [0] * 3,
                    "white": [gain + dark] * 3,
                    "gray": [1] * 3,
                    "glossy_direct_black": [math.exp(-(((view + light) / (22 if axis == "u" else 11)) ** 2))] * 3,
                    "camera_m": position("camera", view),
                    "light_m": position("light", light),
                    "cpu_gain": gain,
                }
            return {"fixture": digest, "host": host, "space": "linear_rec709", "rows": rows,
                    "seed": seed, "exposure": 0, "samples": 32, "version": "synthetic-test",
                    "adapter": "synthetic-test", "backend": "synthetic-test"}

        cycles = [packet("cycles", seed) for seed in (1, 2)]
        studio = [packet("studio_wgpu_plate", seed) for seed in (1, 2)]
        ue = [
            {f"{name}-{angle}": [reference(name, angle)["gain"]] * 3 for name in SAMPLES for angle in ANGLES}
            for _ in range(2)
        ]
        row = key(("100d", "v", 85, 30, 1))
        report = compare(cycles, studio, ue)
        self.assertAlmostEqual(report["rows"][row]["cycles"]["min_contrast_over_matched_opaque"],
                               reference("100d", 85)["gain"] - 0.001)
        cycles[1]["rows"][row]["white"] = [0] * 3
        with self.assertRaisesRegex(ValueError, row):
            compare(cycles, studio, ue)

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

    def test_capture_rejects_duplicate_rows_and_nested_fields(self):
        label = key(("opaque", "u", 85, 30, 1))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "receipt.json"
            path.write_text(f'{{"rows":{{"{label}":{{"white":[0,0,0]}}}}}}')
            self.assertEqual(read_capture(path)["rows"][label]["white"], [0, 0, 0])
            for invalid in (
                f'{{"rows":{{"{label}":{{"white":[1,1,1]}},"{label}":{{"white":[0,0,0]}}}}}}',
                f'{{"rows":{{"{label}":{{"white":[1,1,1],"white":[0,0,0]}}}}}}',
                '{"host":"other","host":"cycles"}',
            ):
                path.write_text(invalid)
                with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "duplicate JSON key"):
                    read_capture(path)

    def test_capture_rejects_nonfinite_json_literals_and_overflow(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "receipt.json"
            for token in ("NaN", "Infinity", "-Infinity", "1e999", "-1e999"):
                path.write_text(f'{{"rows":{{"opaque":{{"white":[{token},0,0]}}}}}}')
                with self.subTest(token=token), self.assertRaisesRegex(ValueError, "nonfinite JSON value"):
                    read_capture(path)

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
