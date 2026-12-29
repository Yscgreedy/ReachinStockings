import hashlib
import math
from pathlib import Path
import tempfile
import unittest

import numpy as np

from skin_lit_response_metrics import (
    GAPS, LEG_SHAPE, PLANE_SHAPE, SPP, checked_edge, checked_file, compare_appearance,
    frame_note, gain, gap_m, identity, leg_row, load_registered, plan, validate_frame,
)

class SkinLitMetricsTests(unittest.TestCase):
    def test_plan_is_unique_and_covers_both_measurement_modes(self):
        frames=list(plan())
        self.assertEqual(len(frames),len(dict(frames)))
        self.assertEqual(sum(kind=="leg" for _,kind in frames),72)
        for seed in (23101,23102):
            for gap in GAPS:
                for sample in (0,2):
                    for stage in ("lit_full","dark_full","dark_alpha"):
                        for b in ("black","white"):
                            self.assertIn(f"leg-{seed}-{gap}-{sample}-{stage}-{b}",dict(frames))
                    for mode in ("direct","gi"):
                        for skin in range(3):
                            for role in ("combined","shadow"):
                                self.assertIn(f"plane-{seed}-{mode}-g{gap}-r{sample}-s{skin}-{role}",dict(frames))

    def test_capture_identity_binds_exact_source_view_and_role(self):
        src={"input":"a","skin":[.12,.052,.031]}
        pin=identity(src)
        key="leg-23101-0-0-lit_full-white"
        tag=frame_note(pin,key)
        self.assertNotEqual(tag,frame_note(identity(dict(src,input="b")),key))
        self.assertNotEqual(tag,frame_note(pin,key.replace("23101","23102")))
        with self.assertRaises(ValueError):
            frame_note(pin,key.replace("lit_full","other"))

    def test_raw_identity_and_dtype_mandatory(self):
        pin=identity({"source":"fixture"})
        role="leg-23101-0-0-lit_full-white"
        rgb=np.zeros((*LEG_SHAPE,3),np.float32)
        header={"Note":frame_note(pin,role),"colorInteropID":"lin_rec709_scene",
                "Software":"Blender 5.3.0","cycles.ViewLayer.samples":str(SPP["leg"])}
        validate_frame(rgb,header,role,pin,LEG_SHAPE)
        for bad in (dict(header,Note=frame_note(pin,role.replace("23101","23102"))),
                    dict(header,colorInteropID="sRGB"),dict(header,Software="Blender 4.3.2"),
                    dict(header,**{"cycles.ViewLayer.samples":"1"})):
            with self.assertRaisesRegex(ValueError,"incorrect EXR"):
                validate_frame(rgb,bad,role,pin,LEG_SHAPE)
        for img in (rgb.astype(np.float16),rgb[:1],np.full_like(rgb,np.inf)):
            with self.assertRaisesRegex(ValueError,"invalid raw"):
                validate_frame(img,header,role,pin,LEG_SHAPE)

    def test_receipt_refuses_missing_or_replaced_file(self):
        with tempfile.TemporaryDirectory() as path:
            p=Path(path)
            (p/"frame").write_bytes(b"raw")
            pin=hashlib.sha256(b"raw").hexdigest()
            self.assertEqual(checked_file(p,"frame",pin),p/"frame")
            with self.assertRaises(ValueError):
                checked_file(p,"frame","0"*64)
            with self.assertRaises(ValueError):
                checked_file(p,"../frame",pin)
            (p/"proxy").symlink_to(p/"frame")
            with self.assertRaises(ValueError):
                checked_file(p,"proxy",pin)

    def test_complete_backing_residual_is_not_an_alpha_error(self):
        a=np.full((8,3),.056)
        dark=np.full((8,3),.132)
        lit=np.full((8,3),.135)
        row=leg_row(lit,dark,a,.055)
        np.testing.assert_allclose(row["full_minus_alpha_rgb"],.076)
        np.testing.assert_allclose(row["lit_minus_dark_rgb"],.003)
        np.testing.assert_allclose(row["alpha_error_rgb"],.001)

    def test_exposure_independent_signed_gain_retained(self):
        white=np.array([[[.4,.5,.6]]])
        black=np.array([[[.1,.2,.7]]])
        np.testing.assert_allclose(gain(white,black),[[[.3,.3,-.1]]])
        with self.assertRaises(ValueError):
            gain(white,black.repeat(2,axis=1))

    def test_shadow_edge_uses_geometry_not_arbitrary_offset(self):
        for gap in GAPS:
            expected=-1000*gap_m(gap)*math.tan(math.radians(32))
            x=(np.arange(PLANE_SHAPE[1])+.5-PLANE_SHAPE[1]/2)*24/PLANE_SHAPE[1]
            profile=np.clip((expected-x)/.5+.5,0,1)*.6+.4
            bare=np.ones((*PLANE_SHAPE,3))
            shadow=bare*profile[None,:,None]
            self.assertAlmostEqual(checked_edge(shadow,bare,gap)["center_mm"],expected,places=6)
            with self.assertRaises(ValueError):
                checked_edge(np.roll(shadow,6,axis=1),bare,gap)

    def test_appearance_no_imposed_double_darkening(self):
        shape=(*PLANE_SHAPE,3)
        bare,yarn,combined,shadow=[np.full(shape,x) for x in (.4,.1,.2,.25)]
        row=compare_appearance(bare,yarn,combined,shadow)
        np.testing.assert_allclose(row["combined_rgb"],.2)
        np.testing.assert_allclose(row["shadow_camera_off_minus_bare_rgb"],-.15)

    def test_registration_missing_or_bad_region_not_accepted(self):
        rows={"gap":[0],"region":[0],"band":[0],"y":[1],"x":[1],"mu":[.9],"depth_mm":[.05]}
        with tempfile.TemporaryDirectory() as path:
            file=Path(path)/"r.npz"
            np.savez(file,**rows)
            with self.assertRaises(ValueError):
                load_registered(file)
