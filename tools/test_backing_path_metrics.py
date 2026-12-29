import unittest

import numpy as np

from backing_path_metrics import CLASSES, CODES, ROLES, SEEDS, cohort_rows, frame_key, verified_partition


def fixture(seed=812, n=63):
    rng = np.random.default_rng(seed)
    paths = {k: rng.uniform(0, .15, (n, 3)).astype(np.float32) for k in CLASSES}
    unit = sum(paths.values())
    coded = sum(paths[k] * CODES[k] for k in CLASSES)
    return {**paths, "unit": unit, "restored": unit.copy(), "coded": coded, "black": np.zeros_like(unit)}


class BackingArrivalTests(unittest.TestCase):
    def test_partition_includes_other_and_preserves_each_channel(self):
        data = fixture()
        parts, err = verified_partition(data, data["unit"])
        self.assertEqual(parts.shape, (4, 63, 3))
        for k, p in zip(CLASSES, parts, strict=True):
            np.testing.assert_array_equal(p, data[k])
        self.assertGreater(parts[3].min(), 0)
        self.assertLess(max(err), 1e-6)

    def test_swap_cannot_pass_even_if_total_preserved(self):
        data = fixture()
        data["glossy"], data["diffuse"] = data["diffuse"], data["glossy"]
        with self.assertRaisesRegex(ValueError, "semantic weights"):
            verified_partition(data, data["unit"])

    def test_single_pixel_conservation_not_only_mean(self):
        data = fixture(n=7000)
        data["other"][135, 1] += .001
        with self.assertRaisesRegex(ValueError, "unit reconstruction"):
            verified_partition(data, data["unit"])

    def test_black_leak_or_late_restore_is_not_a_valid_control(self):
        for role, label in [("black", "black backing"), ("restored", "A/B/A")]:
            with self.subTest(role=role):
                data = fixture()
                data[role][4, 0] += .002
                with self.assertRaisesRegex(ValueError, label):
                    verified_partition(data, data["unit"])

    def test_foreign_pinned_gain_rejected_before_classification(self):
        data = fixture()
        with self.assertRaisesRegex(ValueError, "pinned v2"):
            verified_partition(data, fixture(155)["unit"])

    def test_missing_extra_nonfinite_and_malformed_frames(self):
        changes = [lambda d: d.pop("coded"), lambda d: d.update(ghost=d["black"]),
                   lambda d: d["glossy"].fill(np.nan), lambda d: d.update(camera=d["camera"][:10])]
        for mutate in changes:
            with self.subTest(mutate=mutate):
                data = fixture()
                mutate(data)
                with self.assertRaises(ValueError):
                    verified_partition(data, data["unit"])

    def test_frame_role_identity_distinct_source_state_camera_and_seed(self):
        s = "c" * 64
        spec = [(v, seed, state, role) for v in ("whole_leg", "instep") for seed in SEEDS
                for state in ("legacy", "refreshed") for role in ROLES]
        self.assertEqual(len({frame_key(s, *x) for x in spec}), len(spec))
        for args in [(s[:63], *spec[0]), (s, "typo", *spec[0][1:]), (s, "instep", True, *spec[0][2:]),
                     (s, "instep", SEEDS[0], "opaque", "unit"), (s, *spec[0][:3], "renamed")]:
            with self.assertRaises(ValueError):
                frame_key(*args)

    def test_cohorts_keep_both_seeds_and_do_not_assume_full_is_alpha(self):
        lanes = {}
        for i, seed in enumerate(SEEDS):
            data = fixture(seed)
            pore = data["camera"] + .12
            lanes[seed] = (data, data["unit"], pore)
        mu = np.repeat([.9, .7, .25], 21)
        regions, valid = np.full(63, 5), np.ones(63, bool)
        d = cohort_rows("instep", regions, mu, valid, lanes)["cohorts"]
        self.assertEqual(set(d), {"instep/front", "instep/middle", "instep/rim"})
        for r in d.values():
            self.assertEqual(r["pixels"], 21)
            np.testing.assert_allclose(r["seeds"][1]["camera_minus_isolated_rgb"], -.12, atol=1e-6)
        duplicate = {s: lanes[SEEDS[0]] for s in SEEDS}
        with self.assertRaisesRegex(ValueError, "independent Cycles seeds"):
            cohort_rows("instep", regions, mu, valid, duplicate)
        with self.assertRaisesRegex(ValueError, "undersampled"):
            cohort_rows("instep", regions, mu, mu > .5, lanes)

    def test_no_measurable_class_is_not_manufactured_or_required(self):
        lanes = {}
        for seed in SEEDS:
            d = fixture(seed)
            d["other"] *= 0
            d["glossy"] *= 0
            d["unit"] = d["restored"] = sum(d[k] for k in CLASSES)
            d["coded"] = sum(d[k] * CODES[k] for k in CLASSES)
            lanes[seed] = (d, d["unit"], d["camera"])
        out = cohort_rows("instep", np.full(63, 5), np.repeat([.9, .7, .25], 21), np.ones(63, bool), lanes)
        for row in out["cohorts"].values():
            for seed in row["seeds"]:
                self.assertEqual(seed["path_rgb"]["other"], [0, 0, 0])
                self.assertEqual(seed["path_rgb"]["glossy"], [0, 0, 0])
