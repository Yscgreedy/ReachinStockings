import hashlib
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np

from highlight_profiles import LegTrack, ProfileSettings, characterize_band, measure_leg_profiles
from measure_bonn_nylon_lobe import angular_profile
from material_repeat_proof import (SCHEMA as REPEAT_SCHEMA, exact_raw_replay,
                                   expected_roles, supplement_rows, supplement_note, verify_repeat_signal)
from measure_reference_studio_highlights import (bound_meta, canonical_sha, checked_file,
                                                observations_for_rig, role_note, verify_exr_header)


class ProfileMeasurementTests(unittest.TestCase):
    def test_resolved_subpixel_fwhm_and_linear_baseline(self):
        x = np.arange(101)
        raw = 0.12+0.002*x+0.5*np.exp(-0.5*((x-51.0)/8.0)**2)
        q, _ = characterize_band(raw,raw)
        self.assertEqual(q["status"],"single")
        self.assertAlmostEqual(q["peak_sample"],51.0,places=3)
        self.assertAlmostEqual(q["peak_luma_over_baseline"],0.5,delta=0.003)
        self.assertAlmostEqual(q["fwhm_px"],18.83856,delta=0.15)

    def test_multiband_flat_truncated_and_noise_are_not_single(self):
        x = np.arange(101)
        g = lambda c: 0.25*np.exp(-0.5*((x-c)/5)**2)
        self.assertEqual(characterize_band(g(32)+g(68))[0]["status"],"multiple")
        self.assertEqual(characterize_band(0.2+0.001*x)[0]["status"],"no_peak")
        self.assertEqual(characterize_band(g(50),g(50)+0.12)[0]["status"],"low_snr")
        edge = np.zeros(101)
        edge[:4] = (0.8,0.6,0.3,0.1)
        self.assertEqual(characterize_band(edge)[0]["status"],"clipped")

    @staticmethod
    def patch():
        xx, yy = np.meshgrid(np.arange(100),np.arange(112))
        mid = 42.0+0.24*(yy-60)
        distance = (xx-mid)/np.sqrt(1+0.24**2)
        ok = abs(distance) < 18
        mask = np.where(ok,1,0)
        base = np.repeat(np.full_like(distance,0.12)[...,None],3,axis=2)
        signal = base+0.18*np.exp(-0.5*(distance/5)**2)[...,None]
        track = LegTrack(1,tuple((42.0+0.24*(y-60),y) for y in (98,77,58,38,15)))
        return signal,base,mask,{"left":track},ok

    def test_both_pair_and_combined_have_labeled_signal_contract(self):
        a,b,m,t,f = self.patch()
        p = measure_leg_profiles(a,m,t,spec_off_rgb=b,repeat_rgb=a,repeat_spec_off_rgb=b,
                                 bare_rgb=b,side_support={1:f})
        json.dumps(p,allow_nan=False)
        self.assertEqual(p["signal_kind"],"matched_specular_intervention")
        c=p["tracks"]["left"]["continuity"]
        self.assertEqual(c["single_of_visible_fraction"],1)
        self.assertGreater(c["longest_unbroken_track_fraction"],0.98)
        anchors = [r for r in p["tracks"]["left"]["sections"] if r["landmark"]]
        self.assertEqual(len(anchors),5)
        self.assertEqual(anchors[0]["landmark"],"thigh")
        self.assertAlmostEqual(anchors[1]["fwhm_px"],11.7741,delta=0.45)
        self.assertTrue(all("bare_combined_luma" in row for row in anchors))
        combined = measure_leg_profiles(a,m,t)
        self.assertEqual(combined["signal_kind"],"combined_descriptive_proxy")

    def test_occluded_width_is_not_redefined_to_visible_strip(self):
        a,b,m,t,f = self.patch()
        m[54:63,34:39] = 2
        report = measure_leg_profiles(a,m,t,spec_off_rgb=b,side_support={1:f})
        rows = report["tracks"]["left"]
        self.assertGreater(rows["continuity"]["counts"]["occluded"],0)
        self.assertLess(rows["continuity"]["longest_unbroken_track_fraction"],0.8)
        self.assertTrue(all("fwhm_px" not in r for r in rows["sections"] if r["status"]=="occluded"))
        self.assertEqual(rows["continuity"]["single_of_visible_fraction"],1)

    def test_center_break_distinguished_from_invalid_scan(self):
        a,b,m,t,f=self.patch()
        xx,yy=np.meshgrid(np.arange(100),np.arange(112))
        center=42.0+np.where(yy<55,8,-8)
        a=b+0.3*np.exp(-0.5*((xx-center)/3)**2)[...,None]
        full = abs(xx-42) < 18
        vertical = {"left": LegTrack(1,tuple((42.0,y) for y in (98,77,58,38,15)))}
        p=measure_leg_profiles(a,full.astype(int),vertical,spec_off_rgb=b,side_support={1:full})
        self.assertIn("center_jump",[x["kind"] for x in p["tracks"]["left"]["continuity"]["breaks"]])

    def test_repeat_tracks_sparse_displaced_or_missing_peaks_even_at_zero_p90(self):
        # 101 samples, 21 stations at 3px. One impulse smooths to [.25,.5,.25],
        # so exact half-height crossings are two pixels apart.
        _, x = np.indices((91, 121))
        mask = (abs(x - 60) <= 50).astype(int)
        tracks = {"leg": LegTrack(1, tuple((60, j) for j in (75, 60, 45, 30, 15)))}
        primary = np.repeat((x == 60)[..., None], 3, axis=2).astype(float)

        def read(first, second):
            return measure_leg_profiles(first, mask, tracks, repeat_rgb=second,
                                        direct_glossy_pass=True)["tracks"]["leg"]

        self.assertNotIn("repeat_agreement", read(primary, None))
        for value, status, kind in ((80, "single", "seed_center_disagreement"),
                                    (-1, "no_peak", "not_both_single")):
            other = primary.copy()
            other[45] = (x[45] == value)[:, None]
            leg = read(primary, other)
            row = leg["sections"][10]
            self.assertEqual(row["repeat_abs_difference_p90"], 0)
            self.assertEqual(row["repeat_band"]["status"], status)
            if value == 80:
                self.assertEqual(row["seed_peak_delta_px"], 20)
                self.assertEqual(row["seed_fwhm_delta_px"], 0)
                self.assertEqual(row["repeat_band"]["fwhm_px"], 2)
            else:
                self.assertNotIn("seed_peak_delta_px", row)
            self.assertEqual(leg["continuity"]["longest_unbroken_arc_px"], 60)
            joint = leg["repeat_agreement"]
            self.assertEqual(joint["breaks"], [{"arc_px": 30, "kind": kind}])
            self.assertEqual(joint["longest_unbroken_arc_px"], 27)
            self.assertEqual(joint, read(other, primary)["repeat_agreement"])

    def test_repeat_width_change_is_observed_but_not_a_position_break(self):
        _, x = np.indices((91, 121))
        mask = (abs(x - 60) <= 50).astype(int)
        tracks = {"leg": LegTrack(1, tuple((60, j) for j in (75, 60, 45, 30, 15)))}
        first = np.repeat((x == 60)[..., None], 3, axis=2).astype(float)
        for support, status in ((abs(x - 60) <= 2, "single"),
                                (abs(x - 60) == 10, "multiple"), (x == 10, "clipped")):
            other = np.repeat(support[..., None], 3, axis=2).astype(float)
            leg = measure_leg_profiles(first, mask, tracks, repeat_rgb=other)["tracks"]["leg"]
            row = leg["sections"][10]
            self.assertEqual(row["repeat_band"]["status"], status)
            if status == "single":
                # Five unit samples give half-height crossings at +/-2.5px.
                self.assertEqual(row["seed_fwhm_delta_px"], 3)
                self.assertAlmostEqual(row["repeat_band"]["fwhm_over_leg_width"], 5 / 101)
                self.assertEqual(leg["repeat_agreement"]["longest_unbroken_arc_px"], 60)
            else:
                self.assertNotIn("seed_fwhm_delta_px", row)
                self.assertEqual(leg["repeat_agreement"]["longest_unbroken_arc_px"], 0)

    def test_joint_arc_checks_both_traces_and_shared_visibility(self):
        y, x = np.indices((91, 121))
        full = abs(x - 60) <= 50
        tracks = {"leg": LegTrack(1, tuple((60, j) for j in (75, 60, 45, 30, 15)))}
        # Each peak is within 10% of its counterpart. Only the repeat jumps 20%.
        a = np.repeat((x == 60)[..., None], 3, axis=2).astype(float)
        b = np.repeat((x == np.where(y > 45, 50, 70))[..., None], 3, axis=2).astype(float)
        mask = full.astype(int)
        mask[30, 55] = 0
        off = np.full_like(a, 0.25)
        report = measure_leg_profiles(a + off, mask, tracks, spec_off_rgb=off,
            repeat_rgb=b + 2 * off, repeat_spec_off_rgb=2 * off, side_support={1: full})
        leg = report["tracks"]["leg"]
        self.assertNotIn("repeat_band", leg["sections"][15])
        joint = leg["repeat_agreement"]
        self.assertEqual(joint["breaks"], [
            {"arc_px": 30, "kind": "center_jump", "traces": ["repeat"]},
            {"arc_px": 45, "kind": "occluded"}])
        self.assertEqual(joint["longest_unbroken_arc_px"], 27)
        self.assertEqual(joint["counts"], {"agreed": 20, "occluded": 1})

    def test_bad_data_and_missing_repeat_pair_refuse(self):
        a,b,m,t,f=self.patch()
        with self.assertRaisesRegex(ValueError,"both frames"):
            measure_leg_profiles(a,m,t,spec_off_rgb=b,repeat_rgb=a)
        with self.assertRaisesRegex(ValueError,"integer first-hit"):
            measure_leg_profiles(a,m.astype(float),t)
        with self.assertRaisesRegex(ValueError,"five"):
            measure_leg_profiles(a,m,{"left":LegTrack(1,((1,1),(2,2)))})
        a[1,1,1]=np.nan
        with self.assertRaisesRegex(ValueError,"finite"):
            measure_leg_profiles(a,m,t)

    def test_glossy_route_and_missing_instep_remain_explicit(self):
        a,b,m,t,f = self.patch()
        partial = {"left": LegTrack(1,t["left"].anchors_px[:-1])}
        result = measure_leg_profiles(a,m,partial,repeat_rgb=a,direct_glossy_pass=True)
        self.assertEqual(result["signal_kind"],"cycles_glossy_direct_times_color")
        self.assertEqual(result["tracks"]["left"]["unobserved_landmarks"],["instep"])
        with self.assertRaisesRegex(ValueError,"conflate"):
            measure_leg_profiles(a,m,t,spec_off_rgb=b,direct_glossy_pass=True)

    def test_studio_role_repeat_seed_and_raw_identity_refusals(self):
        meta = {"seed":31,"lights":{"strip":{}},"materials":{"native":{}},
                "observations":[{"rig":"strip","lane":lane,"path":"strip-"+lane,"source":"native",
                    "seed":31+(lane=="repeat"),"files_sha256":{"passes.exr":str(i)*64}}
                    for i,lane in enumerate(("bare","native","repeat"),1)]}
        self.assertEqual(set(observations_for_rig(meta,"strip")),{"bare","native","repeat"})
        meta["observations"][2]["seed"]=31
        with self.assertRaisesRegex(ValueError,"provenance"):
            observations_for_rig(meta,"strip")
        meta["observations"][2]["seed"]=32
        meta["observations"][2]["files_sha256"]=meta["observations"][1]["files_sha256"]
        with self.assertRaisesRegex(ValueError,"Duplicated EXR"):
            observations_for_rig(meta,"strip")

    def test_external_manifest_bind_rejects_rehashed_relabel_and_file_substitution(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            stage = b'{"camera":"fixed"}'
            (root/"stage.json").write_bytes(stage)
            packet = {"schema":"reachin.reference-studio.v1","status":"complete",
                      "orient":"top-left pixel centers","blender":"5.3.0","build":"02f0899d78e3",
                      "device":"Cycles CPU","seed":31,"samples":20,"fixed_stage_sha256":hashlib.sha256(stage).hexdigest()}
            path=root/"manifest.json"
            path.write_text(json.dumps(packet))
            digest=hashlib.sha256(path.read_bytes()).hexdigest()
            self.assertEqual(bound_meta(root,digest),packet)
            packet["seed"]=32
            path.write_text(json.dumps(packet))
            with self.assertRaisesRegex(ValueError,"hash mismatch"):
                bound_meta(root,digest)
            path.write_text(json.dumps(packet|{"seed":31}))
            (root/"stage.json").write_text('{"camera":"shifted"}')
            with self.assertRaisesRegex(ValueError,"stage identity"):
                bound_meta(root,digest)
            pixels=root/"passes.exr"
            pixels.write_bytes(b"linear-byte-fixture")
            bind=hashlib.sha256(pixels.read_bytes()).hexdigest()
            self.assertEqual(checked_file(pixels,bind,root=root),pixels)
            pixels.write_bytes(b"relabeled-display-or-wrong-pixels")
            with self.assertRaisesRegex(ValueError,"hash mismatch"):
                checked_file(pixels,bind,root=root)

    def test_expected_scene_role_and_actual_exr_note_bind_each_other(self):
        meta = {"sample":"MIST55D","fixed_stage_sha256":"stage","first_hit_sha256":"mask","samples":20,
                "materials":{"native":{"rendered_material_graph_sha256":"material",
                    "effective_recipe_sha256":"recipe","blend_sha256":"blend"}},
                "lights":{"strip":{"shape":"RECTANGLE","width_m":.09}}}
        role = {"sample":"MIST55D","rig":"strip","lane":"repeat","stage":"stage","mask_sha256":"mask",
                "material_source":"native","material_sha256":"material","recipe_sha256":"recipe",
                "blend_sha256":"blend","light_sha256":canonical_sha(meta["lights"]["strip"]),
                "garment_hidden":False,"skirt_shadows":{"skirt":True},"seed":32,"samples":20}
        item = {"source":"native","seed":32,"role":role}
        note = role_note(meta,item,"strip","repeat")
        verify_exr_header({"Note":note,"cycles.ViewLayer.samples":"20"},note,20)
        with self.assertRaisesRegex(ValueError,"Note"):
            verify_exr_header({"Note":note,"cycles.ViewLayer.samples":"21"},note,20)
        with self.assertRaisesRegex(ValueError,"Note"):
            verify_exr_header({"Note":"tampered","cycles.ViewLayer.samples":"20"},note,20)
        with self.assertRaisesRegex(ValueError,"role disagrees"):
            role_note(meta,item|{"role":role|{"seed":31}},"strip","repeat")
        with self.assertRaisesRegex(ValueError,"role disagrees"):
            role_note(meta,item|{"role":role|{"light_sha256":"other"}},"strip","repeat")

    def test_material_supplement_roles_bind_parent_and_repeat_identity(self):
        light = {"shape":"RECTANGLE","width_m":.09}
        meta={"sample":"MIST55D","fixed_stage_sha256":"stage","first_hit_sha256":"mask",
              "seed":31,"samples":20,"runner_files":{"capture.py":"capture","masks.py":"masks"},
              "materials":{"native":{},"material":{"rendered_material_graph_sha256":"material",
                 "effective_recipe_sha256":"recipe","blend_sha256":"blend"}},
              "lights":{"strip":light},"observations":[]}
        source_role={"sample":"MIST55D","rig":"strip","lane":"material","stage":"stage","mask_sha256":"mask",
                     "material_source":"material","material_sha256":"material","recipe_sha256":"recipe",
                     "blend_sha256":"blend","light_sha256":canonical_sha(light),"garment_hidden":False,
                     "skirt_shadows":{"skirt":True},"seed":31,"samples":20}
        for i,lane in enumerate(("bare","native","repeat","material"),1):
            row={"rig":"strip","lane":lane,"path":"strip-"+lane,"seed":31+(lane=="repeat"),
                 "source":"material" if lane=="material" else "native","files_sha256":{"passes.exr":str(i)*64}}
            if lane=="material":
                row["role"]=source_role
            meta["observations"].append(row)
        roles=expected_roles(meta,"source-manifest")
        self.assertEqual(roles["material_replay"]["seed"],31)
        self.assertEqual(roles["material_repeat"]["seed"],32)
        self.assertNotEqual(supplement_note(roles["material_replay"]),supplement_note(roles["material_repeat"]))
        packet={"schema":REPEAT_SCHEMA,"status":"complete","source_studio_manifest_sha256":"source-manifest",
                "source_stage_sha256":"stage","source_mask_sha256":"mask","source_runner_files":meta["runner_files"],
                "observations":[{"lane":lane,"path":"strip-"+lane,"role":role,"files_sha256":{"passes.exr":str(i)*64}}
                    for i,(lane,role) in enumerate(roles.items(),5)]}
        self.assertEqual(set(supplement_rows(packet,meta,"source-manifest")),set(roles))
        with self.assertRaisesRegex(ValueError,"exact source"):
            supplement_rows(packet,meta,"other-source")
        packet["observations"][1]["role"]["seed"]=31
        with self.assertRaisesRegex(ValueError,"seed mismatch"):
            supplement_rows(packet,meta,"source-manifest")

    def test_same_combined_and_glossy_product_not_enough_to_forge_raw_replay(self):
        plane = np.full((4,4,3),.2,dtype=np.float32)
        frame={"combined":plane,"glossy_direct":plane,"glossy_color":plane,"glossy":plane*plane}
        self.assertEqual(set(exact_raw_replay(frame,frame).values()),{0.0})
        altered=frame|{"glossy_direct":plane*2,"glossy_color":plane/2}
        np.testing.assert_array_equal(altered["glossy"],frame["glossy"])
        with self.assertRaisesRegex(ValueError,"glossy_direct"):
            exact_raw_replay(frame,altered)
        hit=np.ones((4,4),dtype=bool)
        with self.assertRaisesRegex(ValueError,"independent decoded repeat"):
            verify_repeat_signal(frame,frame,hit,"candidate")
        self.assertGreater(verify_repeat_signal(frame,frame|{"glossy":frame["glossy"]+.01},hit,"candidate"),0)

    def test_bp_camera_angular_descriptive_width(self):
        theta=np.arange(-2,77,6)
        x=np.exp(-0.5*((theta-40)/10)**2)
        v=angular_profile(theta,x)
        self.assertEqual(v["peak_sample_deg"],40)
        self.assertAlmostEqual(v["fwhm_deg"],23.55,delta=0.6)
        self.assertEqual(angular_profile(theta,np.ones(len(theta)))["status"],"no_peak")


if __name__ == "__main__":
    unittest.main()
