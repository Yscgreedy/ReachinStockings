import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import calibrate
import filament_reference
import identifiability as ident
import numpy as np


class IdentifiabilityTests(unittest.TestCase):
    def test_observation_design_and_noise(self):
        p = [.62, .38, 1.54]
        j = ident.optical_jacobian([0, 15, 30, 45, 70, 80, 60], p)
        normal = ident.sensitivity(np.repeat(j[:1], 6, axis=0), .002, j[-1:])
        self.assertEqual(normal["rank"], 1)
        self.assertNotIn("parameter_sd", normal)
        one = ident.sensitivity(j[:-1], .002, j[-1:])
        two = ident.sensitivity(j[:-1], .004, j[-1:])
        self.assertEqual(one["rank"], 3)
        self.assertAlmostEqual(two["prediction_sd"][0], 2 * one["prediction_sd"][0])

    def test_optical_recovery_excludes_signed_repeats(self):
        x = np.array([0, 15, 30, 45, 70, 80, 60, -60, 60])
        p = [.62, .38, 1.54]
        y = ident.transmit(x, p)
        fit = ident.fit_optics(x, y, .002)
        np.testing.assert_allclose(fit["parameters"], p, atol=1e-6)
        y[-3:] += .1
        other = ident.fit_optics(x, y, .002)
        self.assertEqual(fit["parameters"], other["parameters"])
        self.assertAlmostEqual(other["holdout_mae"], .1)
        y[-1] = 1.01
        noisy = ident.fit_optics(x, y, .002)
        self.assertEqual(fit["parameters"], noisy["parameters"])
        self.assertEqual(noisy["observations_above_one"], {"train": 0, "holdout": 1})
        self.assertEqual(noisy["holdout_deg"], [60., 60., 60.])
        self.assertLess(noisy["train_mae_T"], 1e-6)

    def test_invalid_measurements(self):
        for angles in [[0, 15, 30, 70], [0, 60, -60, 15], [0, 15, 60, 90]]:
            with self.assertRaises(ValueError):
                ident.fit_optics(angles, [.5]*4, .002)
        with self.assertRaises(ValueError):
            ident.sensitivity(np.eye(2), 0, np.eye(2))
        for jac, held in [
            (np.empty((0, 2)), np.eye(2)),
            (np.eye(2), np.eye(3)),
            (np.array([[np.nan]]), np.ones((1, 1))),
        ]:
            with self.assertRaises(ValueError):
                ident.sensitivity(jac, .01, held)

    def test_covariance_matches_diagonal_jacobian(self):
        result = ident.sensitivity(np.diag([2., 4.]), .2, [[1., 1.]])
        np.testing.assert_allclose(result["parameter_sd"], [.1, .05])
        np.testing.assert_allclose(result["prediction_sd"], [np.hypot(.1, .05)])

    def test_cli_preserves_existing_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "identifiability.json"
            target.write_text("existing report", encoding="utf-8")
            with patch("sys.argv", ["identifiability.py", "--out", tmp]), \
                    patch.object(ident, "mechanics", side_effect=AssertionError("should fail preflight")):
                with self.assertRaises(SystemExit):
                    ident.main()
            self.assertEqual(target.read_text(encoding="utf-8"), "existing report")

    def test_unloading_breaks_loading_ambiguity(self):
        basis = calibrate.spring_basis(np.r_[100:121, 119:99:-1],
                                       np.full(3, 100.), np.array([1., .5, .1]))
        self.assertEqual(np.linalg.matrix_rank(basis[:21]), 1)
        self.assertEqual(np.linalg.matrix_rank(basis), 3)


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

    def test_yarn_level_holdout_and_rust_replay(self):
        data_dir = self.folder / "data"
        out_dir = self.folder / "out"
        fab_dir = data_dir / "SJ_TEST"
        fab_dir.mkdir(parents=True)
        out_dir.mkdir(parents=True)

        yarns = {
            "75D/72F Polyester": {"denier_g_9000m": 75, "stiffness": 10.0},
            "20D Spandex": {"denier_g_9000m": 20, "stiffness": 0.02},
        }
        fabrics = {
            "SJ_TEST": {
                "composition": [
                    {"name": "75D/72F Polyester", "percentage": 0.9, "count": 1},
                    {"name": "20D Spandex", "percentage": 0.1, "count": 1},
                ],
                "density_g_m2": 159.0,
                "thickness_mm": 0.43,
                "repeat_size_mm": [0.4, 0.5],
                "finishes": [],
                "stretch": {
                    "weft": "SJ_TEST/stretch-weft.csv",
                    "warp": "SJ_TEST/stretch-warp.csv",
                    "bias": "SJ_TEST/stretch-bias.csv",
                },
                "poisson": {
                    "weft": "SJ_TEST/poisson-weft.csv",
                    "warp": "SJ_TEST/poisson-warp.csv",
                    "bias": "SJ_TEST/poisson-bias.csv",
                },
                "pearloop": {
                    "weft": "SJ_TEST/pearloop-weft.csv",
                    "warp": "SJ_TEST/pearloop-warp.csv",
                    "bias": "SJ_TEST/pearloop-bias.csv",
                },
            }
        }
        (data_dir / "yarns.json").write_text(json.dumps(yarns), encoding="utf-8")
        (data_dir / "fabrics.json").write_text(json.dumps(fabrics), encoding="utf-8")

        def write_stretch(fname, k_load, k_unload, mutate_holdout=0.0):
            up = np.linspace(0.0, 1.0, 51)
            dn = np.linspace(1.0, 0.0, 51)[1:]
            rows = ["elongation,force,tag"]
            for e in up:
                f = k_load * e + (mutate_holdout if 0.4 < e < 0.6 else 0.0)
                rows.append(f"{e:.6f},{f:.6f},loading")
            for e in dn:
                f = max(k_unload * e, 0.0) + (mutate_holdout if 0.4 < e < 0.6 else 0.0)
                rows.append(f"{e:.6f},{f:.6f},unloading")
            (fab_dir / fname).write_text("\n".join(rows) + "\n", encoding="utf-8")

        write_stretch("stretch-weft.csv", 4.0, 3.0)
        write_stretch("stretch-warp.csv", 8.0, 6.0)
        write_stretch("stretch-bias.csv", 5.0, 4.0)

        for d in ("weft", "warp", "bias"):
            p_rows = ["elongation,compression"] + [f"{e:.3f},{0.35 * e:.6f}" for e in np.linspace(0.0, 0.8, 5)]
            (fab_dir / f"poisson-{d}.csv").write_text("\n".join(p_rows) + "\n", encoding="utf-8")
            l_rows = ["distance,loop_height,loop_width,loop_polyline"] + [
                f"{dist:.3f},{0.05:.6f},{0.025:.6f},[]" for dist in [0.04, 0.06, 0.08]
            ]
            (fab_dir / f"pearloop-{d}.csv").write_text("\n".join(l_rows) + "\n", encoding="utf-8")

        rep1 = calibrate.yarn_level(self.folder, out_dir, run_replay=True)
        sj1 = rep1["fabrics"]["SJ_TEST"]
        self.assertAlmostEqual(sj1["poisson"]["weft"]["raw_poisson"], 0.35, places=6)
        self.assertAlmostEqual(sj1["bias_shear"]["shear_n_m"], 0.25 * (5.0 / 0.06), places=3)
        self.assertAlmostEqual(sj1["pearloop"]["weft"]["ref_aspect_ratio"], 2.0, places=6)
        self.assertLessEqual(sj1["weft"]["rust_max_abs_error_N"], 1e-9)
        self.assertLessEqual(sj1["warp"]["rust_max_abs_error_N"], 1e-9)

        # Mutate forces strictly inside holdout (0.4, 0.6): fitted springs MUST remain identical.
        write_stretch("stretch-weft.csv", 4.0, 3.0, mutate_holdout=100.0)
        rep2 = calibrate.yarn_level(self.folder, out_dir, run_replay=False)
        self.assertEqual(sj1["weft"]["springs"], rep2["fabrics"]["SJ_TEST"]["weft"]["springs"])

        # High measured knit Poisson ratio (e.g. SJ10) must stay unclamped within [0, 0.95]; >0.95 clamps to 0.95.
        for d, nu in (("weft", 0.75), ("warp", 1.10), ("bias", 0.35)):
            p_rows = ["elongation,compression"] + [f"{e:.3f},{nu * e:.6f}" for e in np.linspace(0.0, 0.8, 5)]
            (fab_dir / f"poisson-{d}.csv").write_text("\n".join(p_rows) + "\n", encoding="utf-8")
        rep_nu = calibrate.yarn_level(self.folder, out_dir, run_replay=False)
        self.assertAlmostEqual(rep_nu["fabrics"]["SJ_TEST"]["poisson"]["weft"]["clamped_poisson"], 0.75, places=6)
        self.assertAlmostEqual(rep_nu["fabrics"]["SJ_TEST"]["poisson"]["warp"]["clamped_poisson"], 0.95, places=6)

        # Measured coupon dimensions and fit parameters are not a measured garment.
        self.assertEqual(rep1["report_version"], 2)
        self.assertFalse(rep1["retained_legacy_profiles"])
        self.assertIsNone(sj1["candidate_profile"])
        self.assertEqual(sj1["coupon_fit"]["scope"], "flat_specimen_only")
        self.assertEqual(sj1["coupon_fit"]["garment_transfer"], "not_validated")
        self.assertEqual(sj1["coupon_fit"]["axes_with_fit"], ["weft", "warp"])
        self.assertFalse((out_dir / "profiles").exists())

        # A new run does not overwrite or advertise an old external candidate.
        old_profile = out_dir / "profiles" / "SJ_TEST.industrial.json"
        old_profile.parent.mkdir()
        old_profile.write_text("old profile", encoding="utf-8")
        write_stretch("stretch-weft.csv", 0.0, 0.0)
        empty = calibrate.yarn_level(self.folder, out_dir, run_replay=False)
        report = empty["fabrics"]["SJ_TEST"]
        self.assertTrue(empty["retained_legacy_profiles"])
        self.assertIsNone(report["candidate_profile"])
        self.assertEqual(report["coupon_fit"]["axes_with_fit"], ["warp"])
        self.assertEqual(old_profile.read_text(encoding="utf-8"), "old profile")

    def test_rt_pair_linear_ratio(self):
        try:
            from PIL import Image
        except ImportError:
            self.skipTest("Pillow not installed")
        in_dir = self.folder / "rt_in"
        out_dir = self.folder / "rt_out"
        in_dir.mkdir()
        out_dir.mkdir()
        # sRGB 128 ~ 0.21586 linear, sRGB 188 ~ 0.50289 linear
        Image.fromarray(np.full((8, 8, 3), 128, dtype=np.uint8)).save(in_dir / "s_R.png")
        Image.fromarray(np.full((8, 8, 3), 188, dtype=np.uint8)).save(in_dir / "s_T.png")
        rep = calibrate.rt_pair(in_dir, out_dir)
        self.assertEqual(rep["kind"], "proxy_uncalibrated_srgb_rt_pair")
        self.assertFalse(rep["radiometric_calibration"])
        pair = rep["pairs"][0]
        r_lin = ((128.0 / 255.0 + 0.055) / 1.055) ** 2.4
        t_lin = ((188.0 / 255.0 + 0.055) / 1.055) ** 2.4
        self.assertAlmostEqual(pair["t_over_r_ratio"], t_lin / r_lin, places=5)

    def test_filament_reference_roi_and_no_leakage(self):
        self.assertEqual(filament_reference.center_roi(423, 1221), (195, 228, 594, 627))
        rng = np.random.default_rng(0)
        training = np.array([True] * 20 + [False] * 20)
        x_good = rng.uniform(0.1, 1.0, size=40)
        x_bad = rng.uniform(0.1, 1.0, size=40)
        observed = 2.0 * x_good + 0.05
        # Make x_bad look great on holdout by overriding holdout only; training still favors config 0.
        observed_mut = observed.copy()
        observed_mut[~training] = 2.0 * x_bad[~training] + 0.05
        pred_grid = np.stack(
            [
                np.column_stack([x_good, x_good]),
                np.column_stack([x_bad, x_bad]),
            ],
            axis=0,
        )
        configs = [(0.0, 0.32), (90.0, 0.60)]
        best = filament_reference.select_best_config(observed_mut, pred_grid, training, configs)
        self.assertEqual(best["ggx_fuzz"]["phi_deg"], 0.0)
        self.assertEqual(best["filament_fuzz"]["phi_deg"], 0.0)
