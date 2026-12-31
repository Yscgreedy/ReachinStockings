"""Portable exact/negative controls for #240's observation input contract."""
import copy
import os
import shutil
import json
from pathlib import Path
import subprocess
import struct
import sys
import zlib
import tempfile
import unittest
from unittest.mock import patch
import check_image_observations as contract

from jsonschema import ValidationError
from check_image_observations import (
    SCHEMA, Draft202012Validator, Dataset, axis_signature, color_summary, field,
    hash_file, make_synthetic, mask_roi, read_json, unknown, validate, write_new,
)


class ObservationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp=tempfile.TemporaryDirectory()
        cls.root=Path(cls.temp.name)/"analytic"
        cls.path=make_synthetic(cls.root)
        cls.base=read_json(cls.path)

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    def get_case(self, pair=False):
        data=copy.deepcopy(self.base)
        ids=("CHARCOAL82D",) if pair else ("black_20d",)
        data["observations"]=[o for o in data["observations"] if o["sample_id"] in ids and o["repeat_id"]=="r0"]
        return data

    def validate_case(self,data,name="case"):
        path=self.root/(name+".json")
        path.write_text(json.dumps(data,allow_nan=True))
        return validate(path)

    def artefact(self,name,payload):
        p=self.root/(name+".json")
        write_new(p,payload)
        return {"path":p.name,"sha256":hash_file(p)}

    def test_full_synthetic_and_schema(self):
        Draft202012Validator.check_schema(read_json(SCHEMA))
        report=validate(self.path)
        self.assertEqual(report["capture_count"],36)
        self.assertEqual(report["groups"],{"front":"train","raking":"holdout"})
        self.assertEqual(report["holdout_status"],"qualified_declared_input_groups")
        self.assertEqual((len(report["train_capture_ids"]),len(report["holdout_capture_ids"])),(18,18))
        self.assertFalse(set(report["train_capture_ids"])&set(report["holdout_capture_ids"]))
        self.assertEqual(report["physical_calibration"],"not_performed")
        self.assertEqual(report["inverse_design"],"not_performed")
        self.assertIsNone(report["transmittance"])
        self.assertEqual(len(report["matched_backing_inputs"]),4)
        self.assertTrue(all(p["status"]=="paired_input_candidate" and p["transmittance"] is None
                            for p in report["matched_backing_inputs"].values()))
        rows=list(report["observations"].values())
        self.assertEqual({o["sample_id"] for o in rows},
                         {"black_20d","opaque_100d","white_rib","terry_sport","MIST55D","CHARCOAL82D"})
        self.assertEqual(sum(len(o["rois"]) for o in rows),72)
        for o in rows:
            if o["sample_id"]=="black_20d":
                self.assertEqual((o["pose_stage"],o["fit_basis"],o["thigh_squish"]),("bind","preview_shape",.38))
            if o["sample_id"]=="white_rib":
                self.assertEqual(o["expected_product_status"]["geometry"],"unsupported")
        for pair in report["matched_backing_inputs"].values():
            self.assertEqual(len(pair["rois"]),2)
            self.assertTrue(all(r["transmittance"] is None for r in pair["rois"].values()))

    def test_analytic_pair_wrong_exposure_skin(self):
        data=self.get_case(pair=True)
        row=next(o for o in data["observations"] if o["split"]=="train" and o["role"]=="sample_white")
        row["condition"]["photometry"]["value"]["exposure_EV"]=1
        row["condition"]["skin"]["value"]["rgb_linear_rec709"][0]=.3
        report=self.validate_case(data,"wrong-exposure-skin")
        bad=report["matched_backing_inputs"][row["pair_id"]]
        self.assertEqual(bad["status"],"blocked")
        self.assertIn("mismatch_photometry",bad["issues"])
        self.assertIn("mismatch_skin",bad["issues"])
        self.assertIsNone(bad["transmittance"])
        self.assertEqual(report["matched_backing_inputs"]["CHARCOAL82D:raking:r0"]["status"],"paired_input_candidate")

    def test_saturated_sensor_blocks_linear_not_display(self):
        data=self.get_case()
        o=data["observations"][0];o["domains"]["linear"]["sensor_clipped"]=True
        report=self.validate_case(data,"sensor-clipped")
        roi=report["observations"][o["capture_id"]]["rois"]["calf"]
        self.assertEqual(roi["status"],"display_only")
        self.assertIsNone(roi["linear_metrics"])
        self.assertIsNotNone(roi["display_metrics"])
        self.assertIn("linear",roi["missing_or_unqualified"])
        stats=color_summary([[255,3,0],[3,3,3]],[0,1],"unknown_rgb8")
        self.assertEqual((stats["pixels_with_max_code"],stats["pixels_with_zero_code"]),(1,1))
        self.assertIn("unknown_transfer",stats["unit"])

    def test_missing_scale_and_low_confidence(self):
        data=self.get_case();o=data["observations"][0]
        o["condition"]["scale"]=unknown("no metric reference")
        o["condition"]["skin"]["confidence"]="low"
        report=self.validate_case(data,"missing-scale")
        roi=report["observations"][o["capture_id"]]["rois"]["calf"]
        self.assertEqual(roi["status"],"display_only")
        self.assertEqual(roi["missing_or_unqualified"],["scale","skin"])
        self.assertEqual(len(roi["recapture_advice"]),2)

    def test_single_uncontrolled_encoded_image(self):
        data=self.get_case();o=data["observations"][0];data["observations"]=[o]
        data["holdout_axis"]="none"
        for k in ("camera","lighting","photometry","scale","skin"):
            o["condition"][k]=unknown("unknown capture conditions")
        o["domains"]["linear"]=None
        for roi in o["rois"]:
            roi["pixels"]["linear"]=None
        report=self.validate_case(data,"single-encoded")
        self.assertTrue(report["single_image_or_no_holdout"])
        self.assertEqual(report["matched_backing_inputs"],{})
        self.assertTrue(all(r["status"]=="display_only" and r["linear_metrics"] is None
                            for r in report["observations"][o["capture_id"]]["rois"].values()))
        self.assertIsNone(report["transmittance"])

    def test_synthetic_cannot_be_measured(self):
        data=self.get_case();data["observations"][0]["condition"]["skin"]["kind"]="measured"
        with self.assertRaisesRegex(ValueError,"synthetic metadata cannot"):
            self.validate_case(data,"fake-measured")

    def test_black_neutral_pose_does_not_mean_target_fit(self):
        data=self.get_case();p=data["observations"][0]["condition"]["pose"]["value"]
        p.update(fit_basis="target_neutral",thigh_squish=0)
        with self.assertRaisesRegex(ValueError,"#60"):
            self.validate_case(data,"fit-conflation")

    def test_wrong_unit_and_camera_scale(self):
        data=self.get_case()
        data["observations"][0]["condition"]["lighting"]["value"]["lights"][0]["strength_unit"]="dB"
        with self.assertRaises(ValidationError):
            self.validate_case(data,"wrong-light-unit")
        data=self.get_case()
        data["observations"][0]["condition"]["camera"]["value"]["horizontal_extent"]["unit"]="deg"
        with self.assertRaisesRegex(ValueError,"extent unit"):
            self.validate_case(data,"wrong-camera-unit")
        data=self.get_case()
        data["observations"][0]["condition"]["scale"]["value"]["reference_length_m"]=2.4
        with self.assertRaisesRegex(ValueError,"metric scale disagrees"):
            self.validate_case(data,"wrong-scale")

    def test_declared_tone_mapping_requires_identity(self):
        data=self.get_case()
        p=data["observations"][0]["condition"]["photometry"]["value"]
        p.update(tone_mapping="declared_display_transform",tone_mapping_id="custom")
        with self.assertRaisesRegex(ValueError,"fingerprint"):
            self.validate_case(data,"tone-mapping-unversioned")

    def test_pose_signature_ignores_alias_and_generation_basis(self):
        p=field({"pose_id":"one","stage":"bind","fit_basis":"preview_shape","thigh_squish":.38,
                 "pose_transform_sha256":"1"*64})
        q=copy.deepcopy(p)
        q["value"].update(pose_id="alias",stage="already_posed",fit_basis="target_neutral",thigh_squish=0)
        self.assertEqual(axis_signature("pose",p),axis_signature("pose",q))

    def test_paired_bare_contrast_and_unknown_product_input(self):
        data=self.get_case(pair=True)
        bare_black=next(o for o in data["observations"] if o["split"]=="train" and o["role"]=="bare_black")
        bare_white=next(o for o in data["observations"] if o["split"]=="train" and o["role"]=="bare_white")
        bare_white["domains"]=copy.deepcopy(bare_black["domains"])
        bare_white["rois"]=copy.deepcopy(bare_black["rois"])
        report=self.validate_case(data,"bare-contrast")
        pair=report["matched_backing_inputs"][bare_white["pair_id"]]
        self.assertEqual(pair["status"],"blocked")
        self.assertIn("insufficient_bare_backing_contrast",pair["rois"]["calf"]["reasons"])

    def test_local_encoded_envelope_synthetic_png(self):
        # Simulate (do NOT claim) the authorized-local envelope using only a
        # procedurally written valid tiny RGB PNG; no real private photo.
        data=self.get_case();o=data["observations"][0];data["observations"]=[o]
        data["holdout_axis"]="none"
        data["origin"]={"kind":"authorized_local","permission_ref":"synthetic-local-envelope-test","redistributable":False}
        for k in ("camera","lighting","photometry","scale","skin"):
            o["condition"][k]=unknown("unavailable in synthetic unknown-photo control")
        raw=Dataset(self.root).json(o["domains"]["encoded"]["file"])
        w,h=raw["frame_px"]
        packed=b"".join(b"\x00"+bytes(c for pixel in raw["pixels"][y*w:(y+1)*w] for c in pixel)
                        for y in range(h))
        def chunk(name, payload):
            return struct.pack(">I",len(payload))+name+payload+struct.pack(">I",zlib.crc32(name+payload)&0xffffffff)
        png=b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">2I5B",w,h,8,2,0,0,0))+chunk(b"IDAT",zlib.compress(packed))+chunk(b"IEND",b"")
        path=self.root/"local-envelope-synthetic.png";path.write_bytes(png)
        source={"path":path.name,"sha256":hash_file(path)}
        o["domains"]["encoded"].update(container="png",file=source,sensor_clipped=None)
        o["domains"]["linear"]=None
        for roi in o["rois"]:
            crop=copy.deepcopy(Dataset(self.root).json(roi["pixels"]["encoded"]))
            crop["image_sha256"]=source["sha256"]
            roi["pixels"]["encoded"]=self.artefact(f"local-envelope-{roi['anchor_id']}-crop",crop)
            roi["pixels"]["linear"]=None
        report=self.validate_case(data,"local-encoded-envelope")
        self.assertEqual(report["evidence"],"authorized_local_declared_adapter_pixels_not_decoded")
        row=report["observations"][o["capture_id"]]
        self.assertFalse(row["domain_provenance"]["encoded"]["native_image_decoder_verified"])
        self.assertTrue(all(r["status"]=="display_only" and r["linear_metrics"] is None for r in row["rois"].values()))
        data["origin"]["redistributable"]=True
        with self.assertRaisesRegex(ValueError,"non-redistributable"):
            self.validate_case(data,"local-envelope-public-reject")

    def test_group_alias_numeric_and_reorder(self):
        data=self.get_case();a,b=data["observations"]
        b["condition"]["lighting"]=copy.deepcopy(a["condition"]["lighting"])
        light=copy.deepcopy(a["condition"]["lighting"]["value"]["lights"][0])
        light["direction"]=[0,0,1]
        a["condition"]["lighting"]["value"]["lights"].append(light)
        b["condition"]["lighting"]["value"]["lights"].insert(0,copy.deepcopy(light))
        b["condition"]["lighting"]["value"]["lights"][0]["strength"]=150.0
        self.assertEqual(axis_signature("lighting",a["condition"]["lighting"]),
                         axis_signature("lighting",b["condition"]["lighting"]))
        with self.assertRaisesRegex(ValueError,"condition alias"):
            self.validate_case(data,"aliased-light-group")

    def test_group_and_burst_leakage(self):
        data=self.get_case();a,b=data["observations"];b["group_id"]=a["group_id"]
        with self.assertRaisesRegex(ValueError,"group crosses"):
            self.validate_case(data,"group-leak")
        data=self.get_case();a,b=data["observations"];b["burst_id"]=a["burst_id"]
        with self.assertRaisesRegex(ValueError,"burst crosses"):
            self.validate_case(data,"repeat-leak")

    def test_raw_image_and_event_reuse_across_split(self):
        data=self.get_case();a,b=data["observations"];b["source_event_id"]=a["source_event_id"]
        with self.assertRaisesRegex(ValueError,"duplicate capture or source event"):
            self.validate_case(data,"event-leak")
        data=self.get_case();a,b=data["observations"];b["domains"]["linear"]["file"]=a["domains"]["linear"]["file"]
        with self.assertRaisesRegex(ValueError,"image bytes reused"):
            self.validate_case(data,"image-leak")

    def test_raw_reused_in_distinct_train_group_light_and_view(self):
        for axis in ("lighting","camera"):
            data=self.get_case();a,b=data["observations"]
            data["holdout_axis"]=axis
            if axis=="camera":
                b["condition"]["camera"]["value"]["position_m"][0]=.5
            clone=copy.deepcopy(a)
            clone.update(capture_id="alias-capture:"+axis,source_event_id="alias-event:"+axis,
                         group_id="distinct-train:"+axis,burst_id="alias-burst:"+axis)
            if axis=="lighting":
                clone["condition"]["lighting"]["value"]["lights"][0]["direction"]=[-1,0,0]
            else:
                clone["condition"]["camera"]["value"]["position_m"][0]=-.5
            data["observations"].append(clone)
            # Same raw originals and mask/crop files, even though the alias
            # declares a distinct train group, event and physical condition.
            with self.assertRaisesRegex(ValueError,"image bytes reused across holdout-axis groups"):
                self.validate_case(data,"same-train-original-"+axis)

    def test_declared_holdout_low_confidence_not_qualified(self):
        data=self.get_case();b=data["observations"][1]
        b["condition"]["lighting"]["confidence"]="low"
        report=self.validate_case(data,"holdout-unqualified")
        self.assertEqual(report["holdout_status"],"declared_groups_unqualified_conditions")
        self.assertIn(b["capture_id"],report["unqualified_holdout_axis_capture_ids"])
        self.assertEqual(report["observations"][b["capture_id"]]["rois"]["calf"]["status"],"display_only")

    def test_authorized_root_ancestor_or_inside_checkout(self):
        outer=Path(self.temp.name)/"ancestor"
        outer.mkdir()
        checkout=outer/"simulated-public-checkout";checkout.mkdir()
        data=self.get_case()
        data["origin"]={"kind":"authorized_local","permission_ref":"synthetic-test","redistributable":False}
        for parent in (outer,checkout):
            manifest=parent/"manifest.json";write_new(manifest,data)
            with patch.object(contract,"ROOT",checkout):
                with self.assertRaisesRegex(ValueError,"dataset root must be disjoint"):
                    validate(manifest)

    def test_manifest_is_regular_file(self):
        with self.assertRaisesRegex(ValueError,"manifest must be a regular file"):
            validate(self.root)
        link=self.root/"manifest-link.json";link.symlink_to(self.path)
        with self.assertRaisesRegex(ValueError,"manifest must be a regular file"):
            validate(link)

    def test_destination_uses_single_validated_evidence(self):
        checkout=Path(self.temp.name)/"fake-checkout-destination";checkout.mkdir()
        out=checkout/"must-not-write.json"
        argv=["check_image_observations.py","--manifest",str(self.path),"--out",str(out)]
        with patch.object(contract,"ROOT",checkout),patch.object(sys,"argv",argv), \
             patch.object(contract,"validate",return_value={"evidence":"authorized_local_declared_adapter_pixels_not_decoded"}) as checked, \
             patch.object(contract,"read_json",side_effect=AssertionError("separate preliminary read")):
            with self.assertRaisesRegex(SystemExit,"authorized local report must stay outside"):
                contract.main()
        checked.assert_called_once()
        self.assertFalse(out.exists())

    def test_paired_groups_cannot_cross_split(self):
        data=self.get_case(pair=True)
        held=next(o for o in data["observations"] if o["split"]=="holdout" and o["role"]=="sample_black")
        # Move a distinct role into an otherwise incomplete training pair.
        data["observations"]=[o for o in data["observations"] if not(o["split"]=="train" and o["role"]=="sample_black")]
        held["pair_id"]="CHARCOAL82D:front:r0"
        with self.assertRaisesRegex(ValueError,"paired backing group crosses"):
            self.validate_case(data,"pair-leak")

    def test_missing_holdout(self):
        data=self.get_case();data["observations"]=data["observations"][:1]
        with self.assertRaisesRegex(ValueError,"missing complete"):
            self.validate_case(data,"missing-holdout")

    def test_centroid_tie_and_mask_duplicate(self):
        data=self.get_case();o=data["observations"][0];roi=o["rois"][0]
        mask={"schema":"reachin.image-roi-mask.v1","frame_px":o["frame_px"],"anchor_id":roi["anchor_id"],
              "registration_id":roi["registration"]["value"]["reference_id"],
              "coordinates":[[x,y] for y in range(7,11) for x in range(7,11)]}
        center,rect,selected=mask_roi(mask,o,roi)
        self.assertEqual((center,rect,len(selected)),([8,8],[3,3,11,11],16))
        mask["coordinates"].append(mask["coordinates"][-1])
        with self.assertRaisesRegex(ValueError,"unique row-major"):
            mask_roi(mask,o,roi)

    def test_edge_window_and_false_available(self):
        data=self.get_case();o=data["observations"][0];roi=o["rois"][0]
        mask=Dataset(self.root).json(roi["mask"]).copy()
        mask["coordinates"]=[[x,y] for y in range(3) for x in range(3)]
        roi["mask"]=self.artefact("edge-mask",mask)
        with self.assertRaisesRegex(ValueError,"ROI window out"):
            self.validate_case(data,"edge-roi")
        data=self.get_case();roi=data["observations"][0]["rois"][0];roi["status"]="unavailable"
        roi["reason"]="not visible"
        with self.assertRaisesRegex(ValueError,"invented pixels"):
            self.validate_case(data,"fake-unavailable")

    def test_region_ablation_is_not_fabrication(self):
        data=self.get_case(pair=True);o=data["observations"][0];roi=o["rois"][0]
        roi.update(status="unavailable",reason="masked by controlled occluder",mask=None,
                   mask_origin=unknown("region occluded"),registration=unknown("region occluded"),
                   pixels={"linear":None,"encoded":None})
        report=self.validate_case(data,"region-ablation")
        result=report["observations"][o["capture_id"]]["rois"]
        self.assertEqual(result["calf"]["status"],"unavailable")
        self.assertEqual(result["cuff"]["status"],"linear_input_candidate")
        pair=report["matched_backing_inputs"][o["pair_id"]]
        self.assertEqual(pair["rois"]["calf"]["status"],"blocked")
        self.assertEqual(pair["rois"]["cuff"]["status"],"paired_input_candidate")

    def test_crop_mismatch_and_encoding_confusion(self):
        data=self.get_case();roi=data["observations"][0]["rois"][0]
        crop=copy.deepcopy(Dataset(self.root).json(roi["pixels"]["linear"]))
        crop["pixels"][0][0]+=.1
        roi["pixels"]["linear"]=self.artefact("corrupted-crop",crop)
        with self.assertRaisesRegex(ValueError,"analytic ROI pixels differ"):
            self.validate_case(data,"crop-mismatch")
        data=self.get_case()
        data["observations"][0]["domains"]["linear"]["encoding"]="srgb_rgb8"
        with self.assertRaisesRegex(ValueError,"linear/encoded domain"):
            self.validate_case(data,"bad-encoding")

    def test_invalid_paths_hash_and_symlink(self):
        for index,path in enumerate(("../manifest.json","/etc/passwd","C:/data/a","a\\b","./manifest.json")):
            data=self.get_case();data["observations"][0]["domains"]["linear"]["file"]["path"]=path
            with self.assertRaisesRegex(ValueError,"invalid relative"):
                self.validate_case(data,f"bad-path-{index}")
        data=self.get_case();data["observations"][0]["domains"]["linear"]["file"]["sha256"]="0"*64
        with self.assertRaisesRegex(ValueError,"SHA-256"):
            self.validate_case(data,"bad-sha")
        data=self.get_case()
        (self.root/"link.json").symlink_to(self.path)
        data["observations"][0]["domains"]["linear"]["file"]["path"]="link.json"
        with self.assertRaisesRegex(ValueError,"symlink"):
            self.validate_case(data,"symlink-path")

    def test_nan_and_duplicate_json_fields(self):
        data=self.get_case();data["observations"][0]["condition"]["photometry"]["value"]["exposure_EV"]=float("nan")
        with self.assertRaisesRegex(ValueError,"non-finite"):
            self.validate_case(data,"nan")
        p=self.root/"duplicate-key.json"
        p.write_text('{"schema":"one","schema":"two"}')
        with self.assertRaisesRegex(ValueError,"duplicate JSON"):
            validate(p)

    def test_cli_and_exclusive_output(self):
        cli=Path(__file__).with_name("check_image_observations.py")
        path=Path(self.temp.name)/"report.json"
        command=[sys.executable,str(cli),"--manifest",str(self.path),"--out",str(path)]
        first=subprocess.run(command,capture_output=True,text=True,check=True)
        self.assertIn("IMAGE_OBSERVATION_V1_PASS",first.stdout)
        original=path.read_bytes()
        second=subprocess.run(command,capture_output=True,text=True)
        self.assertNotEqual(second.returncode,0)
        self.assertEqual(path.read_bytes(),original)
        bad=self.root/"invalid-cli.json";bad.write_text('{"schema":"invalid"}')
        absent=path.with_name("must-not-exist.json")
        failed=subprocess.run([sys.executable,str(cli),"--manifest",str(bad),"--out",str(absent)],
                              capture_output=True,text=True)
        self.assertNotEqual(failed.returncode,0)
        self.assertFalse(absent.exists())




class LocalExrTests(unittest.TestCase):
    """Real EXR container controls, not real photos or physical measurements."""
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory()
        self.root=Path(self.temp.name)
        self.python=os.environ.get("REACHIN_EXR_PYTHON",sys.executable)
        self.base=read_json(make_synthetic(self.root/"analytic"))
        self.obs=self.base["observations"][0]
        self.base["observations"]=[self.obs]
        self.base["origin"]={"kind":"authorized_local","permission_ref":"public-fixture-local-test","redistributable":False}
        self.base["holdout_axis"]="none"
        self.obs["domains"]["encoded"]=None
        self.obs["condition"]={k:unknown("fixture conditions not claimed") for k in self.obs["condition"]}
        self.obs["background"]=unknown("fixture conditions not claimed")
        self.obs["rois"]=self.obs["rois"][:1]
        self.roi=self.obs["rois"][0]
        self.roi["pixels"]["encoded"]=None
        self.capture=self.root/"capture.exr"
        self.receipt=self.root/"capture-receipt.json"
        self.manifest=self.root/"manifest.json"
        self.crop=self.root/"crop.json"
        self.mask=self.root/"mask.json"

    def tearDown(self):
        self.temp.cleanup()

    def child(self, code,*args):
        return subprocess.check_output([self.python,"-c",code,*map(str,args)],text=True)

    def build(self, mode="float", actual=None):
        if actual:
            shutil.copyfile(actual,self.capture)
        else:
            self.child("""
import sys,OpenEXR,numpy as np
path,mode=sys.argv[1:]
y,x=np.indices((17,17),dtype=np.float32)
a=(x+2*y+1)/64
if mode=="nan": a[0,0]=np.nan
if mode=="half": a=a.astype(np.float16)
colors={k:a+i/16 for i,k in enumerate("RGB")}
if mode=="wrong-channel": colors["Q"]=colors.pop("B")
OpenEXR.File({"type":OpenEXR.scanlineimage,"Note":"capture-role-0"},colors).write(path)
""", self.capture,mode)
        # Independent sidecar construction for the known valid RGB fixture.
        data=json.loads(self.child("""
import sys,json,OpenEXR,numpy as np
f=OpenEXR.File(sys.argv[1],separate_channels=True)
p=f.channels()
a=p["R"].pixels
h,w=a.shape
x,y=w//2-5,h//2-5
rgb=np.stack([p[k].pixels for k in "RGB"],axis=-1) if set("RGB")<=set(p) else np.zeros((h,w,3))
pixels=np.nan_to_num(rgb[y:y+11,x:x+11]).reshape(-1,3).tolist()
print(json.dumps({"frame":[w,h],"pixels":pixels}))
""",self.capture))
        w,h=data["frame"];self.obs["frame_px"]=[w,h]
        rgb=data["pixels"]
        source={"path":self.capture.name,"sha256":hash_file(self.capture)}
        self.obs["domains"]["linear"].update(container="openexr",file=source,sensor_clipped=None)
        reg=self.roi["registration"]["value"]["reference_id"]
        self.mask.write_text(json.dumps({"schema":"reachin.image-roi-mask.v1","frame_px":[w,h],
            "anchor_id":self.roi["anchor_id"],"registration_id":reg,
            "coordinates":[[x,y] for y in range(h//2-2,h//2+3) for x in range(w//2-2,w//2+3)]}))
        self.roi["mask"]={"path":self.mask.name,"sha256":hash_file(self.mask)}
        self.crop.write_text(json.dumps({"schema":"reachin.image-roi-pixels.v1","image_sha256":source["sha256"],
            "frame_px":[w,h],"rect_xywh":[w//2-5,h//2-5,11,11],"encoding":"scene_linear_rec709_float32","pixels":rgb}))
        self.roi["pixels"]["linear"]={"path":self.crop.name,"sha256":hash_file(self.crop)}
        self.manifest.write_text(json.dumps(self.base))
        self.binding={"capture_id":self.obs["capture_id"],"source_event_id":self.obs["source_event_id"],
            "role":self.obs["role"],"frame_px":[w,h],"sha256":source["sha256"],"note":None if actual else "capture-role-0"}
        self.write_receipt()

    def write_receipt(self):
        self.receipt.write_text(json.dumps({"schema":"reachin.local-exr-receipt.v1","captures":[self.binding]}))

    def check(self):
        return validate(self.manifest,exr_receipt=self.receipt,exr_receipt_sha=hash_file(self.receipt),exr_python=self.python)

    def cli(self, out):
        return subprocess.run([sys.executable,str(Path(contract.__file__)),"--manifest",str(self.manifest),"--out",str(out),
            "--verify-local-exr",str(self.receipt),"--exr-receipt-sha256",hash_file(self.receipt),"--exr-python",self.python],
            capture_output=True,text=True)

    def test_verified_real_container_and_legacy_cli(self):
        actual=os.environ.get("REACHIN_PUBLIC_EXR_TEST_SOURCE")
        self.build(actual=actual)
        old=validate(self.manifest)
        self.assertEqual(old["evidence"],"authorized_local_declared_adapter_pixels_not_decoded")
        out=self.root/"verified.json"
        run=self.cli(out)
        self.assertEqual(run.returncode,0,run.stderr)
        verified=read_json(out)
        self.assertEqual(verified["evidence"],"authorized_local_exr_crop_verified")
        row=verified["observations"][self.obs["capture_id"]]
        self.assertTrue(row["domain_provenance"]["linear"]["native_image_decoder_verified"])
        self.assertEqual(row["rois"][self.roi["anchor_id"]]["pixel_evidence"],"verified_local_exr_exact_crop")
        self.assertIsNone(row["rois"][self.roi["anchor_id"]]["linear_metrics"])
        self.assertEqual(verified["physical_calibration"],"not_performed")
        digest=hash_file(out)
        self.assertNotEqual(self.cli(out).returncode,0)
        self.assertEqual(hash_file(out),digest)

    def test_rehashed_tampered_crop_and_orientation(self):
        self.build()
        crop=read_json(self.crop)
        for change in ("pixel","flip"):
            bad=copy.deepcopy(crop)
            if change=="pixel": bad["pixels"][0][0]+=.01
            else: bad["pixels"]=[p for y in reversed(range(11)) for p in crop["pixels"][11*y:11*y+11]]
            self.crop.write_text(json.dumps(bad))
            self.roi["pixels"]["linear"]["sha256"]=hash_file(self.crop)
            self.manifest.write_text(json.dumps(self.base))
            self.assertEqual(validate(self.manifest)["evidence"],"authorized_local_declared_adapter_pixels_not_decoded")
            self.assertRaisesRegex(ValueError,"decoded EXR crop differs",self.check)
        out=self.root/"rejected.json"
        self.assertNotEqual(self.cli(out).returncode,0)
        self.assertFalse(out.exists())

    def test_role_and_receipt_and_note(self):
        self.build()
        self.binding["role"]="bare_body";self.write_receipt()
        self.assertRaisesRegex(ValueError,"receipt identity",self.check)
        self.binding["role"]=self.obs["role"];self.binding["note"]="wrong stamp";self.write_receipt()
        self.assertRaisesRegex(ValueError,"EXR decode rejected",self.check)
        self.assertRaisesRegex(ValueError,"receipt SHA mismatch",validate,self.manifest,
            exr_receipt=self.receipt,exr_receipt_sha="0"*64,exr_python=self.python)

    def test_reject_half_float(self):
        self.build("half")
        self.assertRaisesRegex(ValueError,"EXR decode rejected",self.check)

    def test_reject_wrong_channel(self):
        self.build("wrong-channel")
        self.assertRaisesRegex(ValueError,"EXR decode rejected",self.check)

    def test_reject_nonfinite_outside_crop(self):
        self.build("nan")
        self.assertRaisesRegex(ValueError,"EXR decode rejected",self.check)

    def test_reject_mismatched_frame(self):
        self.build()
        # Keep manifest, receipt and sidecar mutually consistent; EXR header
        # must still be authoritative for the declared pixel grid.
        self.obs["frame_px"][0]+=1
        frame=self.obs["frame_px"]
        for path,ref in ((self.mask,self.roi["mask"]),(self.crop,self.roi["pixels"]["linear"])):
            data=read_json(path);data["frame_px"]=frame
            path.write_text(json.dumps(data));ref["sha256"]=hash_file(path)
        self.binding["frame_px"]=frame;self.write_receipt()
        self.manifest.write_text(json.dumps(self.base))
        self.assertRaisesRegex(ValueError,"EXR decode rejected",self.check)


if __name__=="__main__":
    unittest.main()
