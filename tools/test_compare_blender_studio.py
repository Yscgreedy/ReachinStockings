"""CPU-only unit and fault-injection tests for tools/compare_blender_studio.py.

Uses only Python stdlib so it runs in CI without Blender, GPU, PIL, or jsonschema:
  python3 -m unittest discover -s tools -p test_compare_blender_studio.py
"""

from __future__ import annotations

import copy
import json
import math
import sys
import unittest
from unittest.mock import patch
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO_ROOT / "tools"))

import compare_blender_studio as cmp_mod  # noqa: E402

SCENE_PATH = REPO_ROOT / "validation" / "comparison-v1" / "scene.json"
EXPECTED_60_PATH = REPO_ROOT / "validation" / "asset-v1" / "expected.json"


def _make_synthetic_leg_pair(width: int, height: int, sigma_u: float, edge_darkening: float):
    """Build a bare/stocking RGB8 pair with a cylinder leg spanning x=[20..80)."""
    bare = bytearray([10, 12, 16] * (width * height))
    stock = bytearray([10, 12, 16] * (width * height))
    x0, x1 = 20, 80
    mid = 0.5 * (x0 + x1 - 1)
    half = 0.5 * (x1 - x0 - 1)
    for y in range(height):
        for x in range(x0, x1):
            u = (x - mid) / half
            # Diffuse bare cylinder skin
            skin = max(0.05, math.sqrt(max(0.0, 1.0 - u * u))) * 0.75
            bi = int(round(max(0.0, min(1.0, skin)) * 255))
            # Sheer stocking with controllable edge darkening and highlight width
            t_profile = 0.55 * (1.0 - edge_darkening * (u * u))
            highlight = 0.40 * math.exp(-0.5 * (u / sigma_u) ** 2)
            sv = skin * t_profile + highlight
            si = int(round(max(0.0, min(1.0, sv)) * 255))
            i = (y * width + x) * 3
            bare[i : i + 3] = bytes((bi, int(bi * 0.8), int(bi * 0.7)))
            stock[i : i + 3] = bytes((si, si, si))
    return bare, stock


class CompareBlenderStudioTests(unittest.TestCase):
    def setUp(self) -> None:
        self.scene = json.loads(SCENE_PATH.read_text(encoding="utf-8"))
        self.expected_60 = json.loads(EXPECTED_60_PATH.read_text(encoding="utf-8"))

    def test_fixtures_share_fixed_scene_controls(self) -> None:
        recipes = [
            json.loads((REPO_ROOT / s["recipe_path"]).read_text(encoding="utf-8"))
            for s in self.scene["samples"]
        ]
        self.assertEqual(self.scene["samples"][0]["id"], "black_sheer_baseline")
        self.assertTrue(self.scene["samples"][0]["is_baseline"])
        for r in recipes:
            self.assertEqual(r["pose"]["mannequin"], self.scene["body"]["mannequin"])
            self.assertEqual(r["style"]["lighting"], self.scene["lighting"]["preset"])
            self.assertTrue(r["export"]["optics_v1"])
            self.assertEqual(r["silhouette"]["cut_type"], "thigh_high")

    def test_projected_rois_stay_inside_frame_and_ordered(self) -> None:
        cam = self.scene["camera"]
        rois = cmp_mod.compute_projected_leg_rois(
            self.expected_60["samples"], cam, cam["width"], cam["height"]
        )
        self.assertEqual([r["label"] for r in rois], ["ankle", "calf", "knee", "thigh", "welt"])
        for r in rois:
            self.assertGreaterEqual(r["x"], 0)
            self.assertGreaterEqual(r["y"], 0)
            self.assertLessEqual(r["x"] + r["width"], cam["width"])
            self.assertLessEqual(r["y"] + r["height"], cam["height"])
            self.assertGreaterEqual(r["width"], 8)
            self.assertGreaterEqual(r["height"], 8)
        # In Y-up view, welt (top) must have smaller screen y than ankle (bottom)
        y_by_label = {r["label"]: r["anchor_px"][1] for r in rois}
        self.assertLess(y_by_label["welt"], y_by_label["thigh"])
        self.assertLess(y_by_label["thigh"], y_by_label["knee"])
        self.assertLess(y_by_label["knee"], y_by_label["calf"])
        self.assertLess(y_by_label["calf"], y_by_label["ankle"])

    def test_leg_region_metrics_sheerness_silhouette_and_highlight_width(self) -> None:
        w, h = 100, 40
        roi = {"label": "calf", "x": 5, "y": 5, "width": 90, "height": 30}
        bare_matte, stock_matte = _make_synthetic_leg_pair(w, h, sigma_u=0.45, edge_darkening=0.55)
        bare_gloss, stock_gloss = _make_synthetic_leg_pair(w, h, sigma_u=0.10, edge_darkening=0.55)
        m_matte = cmp_mod.analyze_leg_region_rgb(bare_matte, stock_matte, w, h, roi)
        m_gloss = cmp_mod.analyze_leg_region_rgb(bare_gloss, stock_gloss, w, h, roi)

        self.assertGreater(m_matte["changed_pixel_count"], 500)
        self.assertGreater(m_matte["mean_leg_width_px"], 50.0)
        self.assertLess(m_matte["silhouette"]["edge_over_center_ratio"], 0.85)
        self.assertLess(
            m_gloss["highlight_width"]["fwhm_px"],
            m_matte["highlight_width"]["fwhm_px"],
        )

    def test_all_fault_injection_checks_trigger_failure(self) -> None:
        beta = 0.45
        calf_rgb8 = [121, 66, 0]
        cpu_t = {
            k: 1.0
            - cmp_mod._eval_opacity_v1_py(
                calf_rgb8[0] / 255.0,
                calf_rgb8[1] / 255.0,
                calf_rgb8[2] / 255.0,
                math.cos(math.radians(float(k))),
                beta,
            )
            for k in ("0", "60", "75")
        }
        snapshot = {
            "tolerances": self.scene["tolerances"],
            "frozen": self.expected_60,
            "legacy_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": self.expected_60["index_crc32"],
                "resolution": self.expected_60["resolution"],
                "denier": 20.0,
                "samples": self.expected_60["samples"],
                "wiring": dict.fromkeys(cmp_mod.REQUIRED_WIRING, True),
            },
            "native_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": self.expected_60["index_crc32"],
                "resolution": self.expected_60["resolution"],
                "denier": 20.0,
                "samples": self.expected_60["samples"],
                "material": {"base_alpha_mode": "CHANNEL_PACKED"},
                "wiring": dict.fromkeys(cmp_mod.REQUIRED_WIRING, True),
            },
            "calf_optics_rgb8": calf_rgb8,
            "fresnel_beta": beta,
            "cpu_transmittance": cpu_t,
            "scene_cfg": self.scene,
        }
        results = cmp_mod.run_fault_injection_suite(snapshot)
        self.assertEqual(len(results), 4)
        for r in results:
            self.assertTrue(r["triggered_failure"], f"Fault did not fail: {r}")
            self.assertTrue(len(r["errors"]) > 0)

    def test_layer1_rejects_equal_but_incomplete_or_drifted_readbacks(self) -> None:
        golden = {
            **self.expected_60,
            "denier": self.expected_60["material"]["denier"],
            "material": {**self.expected_60["material"], "base_alpha_mode": "CHANNEL_PACKED"},
            "wiring": dict.fromkeys(cmp_mod.REQUIRED_WIRING, True),
        }
        tol = self.scene["tolerances"]["contract_60"]
        self.assertTrue(cmp_mod.validate_layer1_parity(golden, golden, tol, self.expected_60)["passed"])
        for mutation in (
            lambda both: both["samples"].clear(),
            lambda both: both["wiring"].clear(),
            lambda both: both["samples"][0]["position_m"].__setitem__(0, 0.123),
            lambda both: both["samples"][0]["normal"].__setitem__(0, math.nan),
            lambda both: both["samples"][0]["uv"].pop(),
            lambda both: both["samples"][0]["pixel"].__setitem__(0, 0),
        ):
            other = copy.deepcopy(golden)
            mutation(other)
            self.assertFalse(cmp_mod.validate_layer1_parity(other, other, tol, self.expected_60)["passed"])

        other = copy.deepcopy(golden)
        other["samples"][0]["tangent"][3] *= -1
        self.assertFalse(cmp_mod.validate_layer1_parity(golden, other, tol, self.expected_60)["passed"])

        other = copy.deepcopy(golden)
        other["material"]["base_alpha_mode"] = "STRAIGHT"
        result = cmp_mod.validate_layer1_parity(golden, other, tol, self.expected_60)
        self.assertFalse(result["passed"])
        self.assertTrue(any("CHANNEL_PACKED" in err for err in result["errors"]))

    def test_layer2_range_and_missing_host_status(self) -> None:
        tol = self.scene["tolerances"]["optics_62_64"]
        cpu = {"0": 0.8, "60": 0.65, "75": 0.55}
        col = {"optics_colorspace": "Non-Color", "transmittance_by_angle_deg": cpu}
        self.assertTrue(cmp_mod.validate_layer2_optics(cpu, col, col, True, tol)["passed"])
        self.assertIsNone(cmp_mod.validate_layer2_optics(cpu, None, None, None, tol)["max_cycles_transmittance_err"])
        for bad in (math.nan, math.inf, -0.1, 1.001):
            mutant = {**col, "transmittance_by_angle_deg": {**cpu, "0": bad}}
            self.assertFalse(cmp_mod.validate_layer2_optics(cpu, mutant, col, True, tol)["passed"])
        self.assertEqual([cmp_mod.evidence_status(True, n, 3) for n in range(4)],
                         ["unverified", "partial", "partial", "verified"])
        self.assertEqual(cmp_mod.evidence_status(False, 3, 3), "failed")

    def test_full_comparison_requires_source_build_scope_and_all_hosts(self) -> None:
        complete = dict(blender_present=True, gpu_status="verified", fresh_build=True,
                        clean_unchanged_source=True, all_samples=True, legacy_checks=True,
                        live_fault=True)
        self.assertTrue(cmp_mod.full_comparison_verified(**complete))
        for field in ("blender_present", "fresh_build", "clean_unchanged_source",
                      "all_samples", "legacy_checks", "live_fault"):
            self.assertFalse(cmp_mod.full_comparison_verified(**{**complete, field: False}), field)
        for gpu_status in ("software_or_unknown", "unverified"):
            self.assertFalse(cmp_mod.full_comparison_verified(**{**complete, "gpu_status": gpu_status}))

    def test_layer3_requires_camera_readback_and_all_regions(self) -> None:
        config = self.scene["camera"]
        eye = cmp_mod.orbit_eye_m(config)
        camera = {
            "vertical_fov_deg": config["vertical_fov_deg"],
            "resolution": [config["width"], config["height"]],
            "eye_m": eye,
            "forward": cmp_mod._vec_norm(cmp_mod._vec_sub(config["target_m"], eye)),
        }
        data = [
            {
                "label": region,
                "changed_pixel_count": 3,
                "sheerness": {"apparent_linear_transmittance": 0.8},
                "silhouette": {"edge_over_center_ratio": 0.7},
                "highlight_width": {"fwhm_px": 4.0},
            }
            for region in cmp_mod.LEG_REGIONS
        ]
        self.assertTrue(cmp_mod.validate_layer3_beauty({"blender": data}, {"blender": camera}, self.scene)["passed"])
        for metrics, actual_camera in (
            (data[:-1], camera),
            (data, {**camera, "vertical_fov_deg": math.nan}),
            (data, {**camera, "eye_m": [4.0, 0.0, 0.0]}),
            (data, {**camera, "forward": []}),
        ):
            self.assertFalse(cmp_mod.validate_layer3_beauty(
                {"blender": metrics}, {"blender": actual_camera}, self.scene
            )["passed"])
        self.assertFalse(cmp_mod.validate_layer3_beauty({"blender": data}, {}, self.scene)["passed"])

    def test_entry_point_does_not_touch_an_existing_output_directory(self) -> None:
        with patch.object(sys, "argv", ["compare", "--out", str(REPO_ROOT), "--skip-blender", "--skip-gpu"]):
            with self.assertRaises(FileExistsError):
                cmp_mod.main()

    def test_unverified_host_report_formatting(self) -> None:
        report = {
            "environment": {
                "git_commit": "abc1234",
                "platform": "test-os",
                "rustc_version": "rustc 1.0",
                "blender_version": "unverified (not found/skipped)",
                "gpu_adapter": "unverified",
                "gpu_status": "unverified",
                "core_abi": "v1.0.0",
            },
            "scene": self.scene,
            "samples": [
                {
                    "id": "black_sheer_baseline",
                    "label": "20D Black",
                    "layer1": {"status": "unverified"},
                    "layer2": {"status": "unverified", "studio_gpu_parity_status": "unverified"},
                    "layer3": {"status": "unverified", "regions_by_column": {}},
                    "unmeasured_items": ["real fabric"],
                }
            ],
            "fault_injection_checks": [
                {
                    "id": "fault_test",
                    "layer": 1,
                    "injected_fault": "x",
                    "triggered_failure": True,
                }
            ],
        }
        md = cmp_mod.format_markdown_report(report)
        self.assertIn("unverified", md)
        self.assertIn("PASS (已拦截)", md)


if __name__ == "__main__":
    unittest.main()
