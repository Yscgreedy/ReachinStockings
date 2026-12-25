"""CPU-only unit and fault-injection tests for tools/compare_blender_studio.py.

Uses only Python stdlib so it runs in CI without Blender, GPU, PIL, or jsonschema:
  python3 -m unittest discover -s tools -p test_compare_blender_studio.py
"""

from __future__ import annotations

import json
import math
import sys
import unittest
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
            "legacy_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": self.expected_60["index_crc32"],
                "denier": 20.0,
                "samples": self.expected_60["samples"],
                "wiring": {
                    "base_color_linked": True,
                    "alpha_linked": True,
                    "normal_linked": True,
                    "displacement_linked": True,
                },
            },
            "native_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": self.expected_60["index_crc32"],
                "denier": 20.0,
                "samples": self.expected_60["samples"],
                "wiring": {
                    "base_color_linked": True,
                    "alpha_linked": True,
                    "normal_linked": True,
                    "displacement_linked": True,
                },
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
