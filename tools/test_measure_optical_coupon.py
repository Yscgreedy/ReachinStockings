from __future__ import annotations

import unittest
from copy import deepcopy

import measure_optical_coupon as coupons


def packet(host="blender_cycles", seed=1, gain=.75):
    _, cases, digest = coupons.load_fixture()
    return {
        "schema": coupons.SCHEMA, "scene_sha256": digest, "host":host,"seed":seed,
        "color_encoding":"scene_linear_rec709","display_transform_applied":False,
        "provenance":{"renderer":"test","version":"1","source_commit":"a"*40,"source_tree":"b"*40,
                      "device":"unit test","exposure":"linear"},
        "cases":[
            {"series":series,"angle_deg":angle,"bare_white":[1]*3,"bare_black":[0]*3,
             "black":[.1]*3,"white":[.1+(gain**2 if series=="plane_stack" else gain)]*3,
             "gray":[.25]*3,"glossy_direct_black":[.08]*3}
            for series,angle in cases
        ],
    }


class CouponTest(unittest.TestCase):
    def test_affine_background_separation_and_repeat(self):
        p=packet()
        out=coupons.summarize([p,packet(seed=2,gain=.73)])
        self.assertEqual(out["hosts"]["studio"],{"status":"unverified"})
        lane=out["hosts"]["blender_cycles"]
        row=lane["series"][0]["observations"][0]
        self.assertAlmostEqual(row["underlying_gain_rgb"][0],.74)
        self.assertAlmostEqual(row["underlying_gain_repeat_range"][0],.02)
        self.assertAlmostEqual(row["direct_glossy_over_gray"],.32)
        self.assertAlmostEqual(row["black_response_over_gray"],.4)
        self.assertGreater(abs(lane["double_independent_layer_residual"][0]["gain_minus_single_squared_rgb"][0]),0)
        single=coupons.summarize([p])["hosts"]["blender_cycles"]
        self.assertIsNone(single["series"][0]["observations"][0]["underlying_gain_repeat_range"])
        self.assertAlmostEqual(single["double_independent_layer_residual"][0]["gain_minus_single_squared_rgb"][0],0)

    def test_fwhm_is_bracketed_or_null(self):
        r=coupons.peak_width([0,10,20,30,40], [0,.5,1,.5,0])
        self.assertEqual(r["peak_angle_deg"],20)
        self.assertAlmostEqual(r["fwhm_deg"],20)
        self.assertEqual(coupons.peak_width([0,10,20],[1,.6,0])["width_status"],"not_bracketed")
        self.assertIsNone(coupons.peak_width([0],[0])["fwhm_deg"])

    def test_missing_pass_preserves_explicit_proxy(self):
        p=packet()
        for case in p["cases"]:
            case.pop("glossy_direct_black")
        lane=coupons.summarize([p])["hosts"]["blender_cycles"]
        self.assertEqual(lane["series"][0]["peak_metric"],"black_response_over_gray")
        self.assertIsNone(lane["series"][0]["observations"][0]["direct_glossy_over_gray"])

    def test_reject_broken_measurements(self):
        mutations = (
            lambda p: p.update(scene_sha256="drifted"),
            lambda p: p.update(display_transform_applied=True),
            lambda p: p.update(seed=True),
            lambda p: p["cases"].pop(),
            lambda p: p["cases"].append(deepcopy(p["cases"][0])),
            lambda p: p["cases"][0].update(bare_white=[0,0,0]),
            lambda p: p["cases"][0].update(gray=[0,0,0]),
            lambda p: p["cases"][0].update(black=[0,float("nan"),0]),
            lambda p: p["cases"][0].update(white=[0,False,0]),
            lambda p: p["cases"][0].pop("glossy_direct_black"),
        )
        for i, mutation in enumerate(mutations):
            with self.subTest(i=i):
                p=packet()
                mutation(p)
                with self.assertRaises(ValueError):
                    coupons.summarize([p])

    def test_native_receipt_required(self):
        p=packet()
        with self.assertRaisesRegex(ValueError,"native"):
            coupons.require_native_blender(coupons.summarize([p]))
        p["provenance"].update({
            "source_kind":"native_plugin_bundled_recipe", "native_binary_sha256":"a"*64,
            "capabilities":{"optics_mode":"optics_v1"},
            "native_generation_receipt":{"actual_library_sha256":"a"*64,
                "vertex_count":100,"polygon_count":99,"effective_recipe_sha256":"b"*64},
        })
        coupons.require_native_blender(coupons.summarize([p]))
        p["provenance"]["native_binary_sha256"]="c"*64
        with self.assertRaisesRegex(ValueError,"digest"):
            coupons.require_native_blender(coupons.summarize([p]))

    def test_reject_duplicate_seed_and_drifted_provenance(self):
        p,q=packet(),packet(seed=2)
        q["provenance"]["version"]="other"
        with self.assertRaisesRegex(ValueError,"provenance differs"):
            coupons.summarize([p,q])
        with self.assertRaisesRegex(ValueError,"duplicate"):
            coupons.summarize([p,deepcopy(p)])


if __name__ == "__main__":
    unittest.main()
