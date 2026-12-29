"""Method, native float-readback and adversarial acceptance tests (no Blender)."""
from copy import deepcopy
import hashlib
import math
from pathlib import Path
import struct
import tempfile
import unittest
import zlib

from curved_optics_exr import read_float_capture, verify_independent_sample
from curved_optics_fixture import (
    HALF_ROI, RESOLUTION, SCHEMA, _rows_for, bound_capture, capture_plan, case_id,
    expected, expected_geometry, expected_materials, geometry_points, measure_row,
    needs_glossy, projection, read_json, reference_owners, scene_stamp, settings,
    source_hashes, summarize, summarize_measurements, transfer, verify_artifacts,
)


def analytical_packet(seed):
    f,radius,digest=settings()
    rows={}
    for case in capture_plan():
        _,axis,theta,mode,light,sample,_=case
        ideal=expected(radius,case)["gain"]
        x,width=projection(radius,theta)
        rad=math.radians(theta)
        n=(math.sin(rad),0,math.cos(rad))
        p=[x,0,radius*n[2]]
        q=[0,0,0] if mode=="fixed" else p
        lam=math.radians(light if mode=="fixed" else light+theta)
        rows[case_id(case)]={
            "projection":{
                "camera_m":[x,0,3],"ortho_width_m":width,"sample_center_m":p,
                "gray_card_normal":list(n),"light_m":[q[0]+2*math.sin(lam),0,q[2]+2*math.cos(lam)],
            },
            "bare_black":[0]*3,"bare_white":[1]*3,"gray":[0.18]*3,
            "black":[0.012]*3,"white":[ideal+0.012]*3,
        }
        if needs_glossy(case):
            lobe=math.exp(-((light-45)/(15 if axis=="u" else 8))**2) if mode=="incident" else (
                0.2 if sample=="main" else 0.0
            )
            rows[case_id(case)]["glossy_direct_black"]=[0.18*lobe]*3
    return {
        "schema":SCHEMA,"fixture_sha256":digest,"host":"blender_cycles_cpu",
        "samples":64,"seed":seed,"blender_version":"5.3.0",
        "color_encoding":"scene_linear_rec709","exposure":0,
        "resolution":[RESOLUTION]*2,"center_roi_half_width_px":HALF_ROI,
        "geometry":expected_geometry(radius),"materials":expected_materials(f),
        "light":{"shape":"SQUARE","power_w":25.0,"side_m":0.16,"reference_distance_m":2.0},
        "multiply_control":{"operands":[[0.25,0.5,1.5,1.0],[0.8,0.6,1.2,1.0]],
                            "expected":[0.2,0.3,1.8],"measured":[0.2,0.3,1.8],"size":[64,64]},
        "git_commit":"0"*40,"git_tree":"1"*40,**source_hashes(),"rows":rows,
    }


def oracle_summary(a,b):
    """Exercise pure numerical policy, not the raw-file acceptance entrypoint."""
    f,radius,digest=settings()
    plan={case_id(case):case for case in capture_plan()}
    return summarize_measurements([a["rows"],b["rows"]],[a,b],f,radius,digest,plan)


def synthetic_exr(scene,role,values,*,zip_blocks=False,pixel_type=2,
                  color="lin_rec709_scene",perturb=0):
    """Tiny procedural EXR writer for independent parser tests, not real-render evidence."""
    glossy=role=="glossy_direct_black"
    names=("B","G","R") if glossy else ("A","B","G","R")
    channels=b"".join(name.encode()+b"\0"+struct.pack("<iB3xii",pixel_type,0,1,1) for name in names)+b"\0"
    def attr(name,kind,data):
        return name.encode()+b"\0"+kind.encode()+b"\0"+struct.pack("<I",len(data))+data
    window=struct.pack("<4i",0,0,63,63)
    header=struct.pack("<II",20000630,2)+b"".join([
        attr("Scene","string",scene.encode()),attr("Software","string",b"Blender 5.3.0"),
        attr("Camera","string",b"<none>" if glossy else b"Coupon Camera"),
        attr("colorInteropID","string",color.encode()),
        attr("cycles.ViewLayer.samples","string",b"64"),
        attr("type","string",b"scanlineimage"),attr("dataWindow","box2i",window),
        attr("displayWindow","box2i",window),attr("channels","chlist",channels),
        attr("compression","compression",b"\3" if zip_blocks else b"\0"),
        attr("lineOrder","lineOrder",b"\0"),
    ])+b"\0"
    by_name=dict(zip(("R","G","B"),values));by_name["A"]=1.0
    height=16 if zip_blocks else 1
    chunks=[]
    for y in range(0,64,height):
        raw=b"".join(
            struct.pack("<64f",*(by_name[name]+(
                perturb if name=="R" and iy==32 and x==32 else 0
            ) for x in range(64)))
            for iy in range(y,y+height) for name in names
        )
        if zip_blocks:
            reordered=raw[::2]+raw[1::2]
            predicted=bytes([reordered[0]])+bytes(
                (b-a+128)&255 for a,b in zip(reordered,reordered[1:])
            )
            encoded=zlib.compress(predicted)
            if len(encoded)<len(raw):
                raw=encoded
        chunks.append(struct.pack("<iI",y,len(raw))+raw)
    cursor=len(header)+8*len(chunks);offsets=[]
    for chunk in chunks:
        offsets.append(cursor);cursor+=len(chunk)
    return header+struct.pack(f"<{len(offsets)}Q",*offsets)+b"".join(chunks)


def raw_case(folder,packet,case):
    """Generate exact synthetic role files to challenge the real verification path."""
    key=case_id(case);row=packet["rows"][key]
    owners=reference_owners()
    row["files"]={}
    roles=["bare_black","bare_white","gray","black","white","glossy_direct_black"]
    for role in roles:
        path=bound_capture(case,role,owners)
        full=folder/path
        full.parent.mkdir(parents=True,exist_ok=True)
        values=tuple(float(f"{v:.5f}") for v in row[role])
        stamp=scene_stamp(packet,path.parts[0],role)
        data=synthetic_exr(stamp,role,values,zip_blocks=True)
        full.write_bytes(data)
        cap=read_float_capture(data,resolution=64,half_roi=12,glossy=role=="glossy_direct_black")
        row[role]=list(cap.mean)
        row["files"][role]={"path":path.as_posix(),"sha256":hashlib.sha256(data).hexdigest()}
    return row


class CurvedOpticsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.a=analytical_packet(1);cls.b=analytical_packet(2)

    def test_curves_and_valid_roi_at_rim(self):
        for shape in ("cylinder","sphere_band"):
            for theta in (0,45,75,85,88):
                points=geometry_points(0.35,shape,theta)
                self.assertEqual(len(points),(2*HALF_ROI)**2)
                self.assertLess(max(abs(math.degrees(math.acos(p[3]))-theta) for p in points),2)
            self.assertLess(projection(0.35,88)[1],projection(0.35,0)[1])

    def test_reference_hole_opaque_static_and_crossings(self):
        self.assertEqual(transfer("hole",0,1),1)
        self.assertEqual(transfer("opaque",0,2),0)
        self.assertAlmostEqual(transfer("100d",0.001,1),3/255)
        self.assertAlmostEqual(transfer("invalid",0.4,1),200/255)
        self.assertAlmostEqual(transfer("coupon",0.4,2),transfer("coupon",0.4,1)**2)
        self.assertGreater(transfer("20d-stretched",0.2,1),transfer("20d",0.2,1))
        self.assertEqual(transfer("full",0.08,1),transfer("full",0.02,1))

    def test_oracle_and_angle_width(self):
        report=oracle_summary(self.a,self.b)
        self.assertEqual(report["cases_per_seed"],len(list(capture_plan())))
        self.assertLess(report["max_abs_gain_error"],1e-12)
        self.assertGreater(report["crossing_controls"]["cylinder-u"]["85"]["min_channel_separation"],0.1)
        self.assertEqual(report["light_sweep_peak_widths"]["sphere_band-v"][0]["peak_angle_deg"],45)
        self.assertGreater(report["light_sweep_peak_widths"]["sphere_band-v"][0]["fwhm_deg"],10)
        self.assertGreater(report["anisotropic_width_ordering"]["sphere_band"]["u_minus_v_min_deg"],2)
        near=report["rows"]["cylinder-u-v85-fixed30-full-x1"]
        self.assertEqual(near["near_dark"],"below_declared_resolving_threshold")

    def test_only_paired_plate_gain_divides_out_added_signal(self):
        row={"bare_black":[0.01]*3,"bare_white":[1.01]*3,"gray":[0.18]*3,
             "black":[0.25]*3,"white":[0.75]*3}
        self.assertEqual(measure_row(row,"toy",reflect=False)["gain_rgb"],[0.5]*3)
        row["bare_white"]=row["bare_black"]
        with self.assertRaisesRegex(ValueError,"bare contrast"):
            measure_row(row,"toy",reflect=False)

    def test_missing_repeat_rows_do_not_pass(self):
        with self.assertRaisesRegex(ValueError,"independent seeds"):
            summarize(self.a,self.a,Path("."),Path("."))
        packet=deepcopy(self.b);packet["rows"].pop(next(iter(packet["rows"])))
        with self.assertRaisesRegex(ValueError,"missing or extra"):
            summarize(self.a,packet,Path("."),Path("."))
        packet=deepcopy(self.b);packet["resolution"]=[512,512]
        with self.assertRaisesRegex(ValueError,"ROI geometry"):
            summarize(self.a,packet,Path("."),Path("."))

    def test_stale_camera_measurement_fails(self):
        packet=deepcopy(self.b)
        packet["rows"]["sphere_band-v-v85-fixed30-coupon-x1"]["projection"]["camera_m"][0]=0
        with self.assertRaisesRegex(ValueError,"projection mismatch"):
            oracle_summary(self.a,packet)

    def test_near_dark_zero_is_not_pass(self):
        packet=deepcopy(self.b)
        row=packet["rows"]["cylinder-u-v85-fixed30-100d-x1"]
        row["white"]=row["black"]
        with self.assertRaisesRegex(ValueError,"not separable"):
            oracle_summary(self.a,packet)

    def test_reflection_missing_cannot_pass(self):
        packet=deepcopy(self.b)
        for key,row in packet["rows"].items():
            if "-incident" in key:
                row["glossy_direct_black"]=[0]*3
        with self.assertRaisesRegex(ValueError,"bounded reflected lobe"):
            oracle_summary(self.a,packet)

    def test_anisotropy_reversed_or_missing_fails(self):
        for reverse in (False,True):
            packets=[deepcopy(self.a),deepcopy(self.b)]
            for packet in packets:
                for case in capture_plan():
                    shape,axis,theta,mode,angle,sample,layers=case
                    if mode=="incident" and axis=="u":
                        other=(shape,"v",theta,mode,angle,sample,layers)
                        u,v=(packet["rows"][case_id(c)] for c in (case,other))
                        old=u["glossy_direct_black"];u["glossy_direct_black"]=v["glossy_direct_black"]
                        if reverse:
                            v["glossy_direct_black"]=old
            with self.assertRaisesRegex(ValueError,"anisotropic"):
                oracle_summary(*packets)

    def test_non_linear_or_duplicates_rejected(self):
        packet=deepcopy(self.b);packet["color_encoding"]="display_tonemapped"
        with self.assertRaisesRegex(ValueError,"scene-linear"):
            summarize(self.a,packet,Path("."),Path("."))
        with tempfile.TemporaryDirectory() as tmp:
            f=Path(tmp)/"duplicate.json";f.write_text('{"case":1,"case":2}')
            with self.assertRaisesRegex(ValueError,"duplicate receipt"):
                read_json(f)
            f.write_text('{"invalid":NaN}')
            with self.assertRaisesRegex(ValueError,"nonfinite"):
                read_json(f)

    def test_required_scene_geometry_light_material_and_compositor_evidence(self):
        f,radius,digest=settings();plan={case_id(c):c for c in capture_plan()}
        for key in ("geometry","light","materials","multiply_control"):
            packet=deepcopy(self.b);packet.pop(key)
            with self.assertRaisesRegex(ValueError,"required evidence"):
                _rows_for(packet,f,radius,digest,plan)
        for key,sub,bad in (
            ("light","power_w",250.0),("geometry","full_longitude_segments",720.1),
            ("materials","coupon",{}),("multiply_control","measured",[0.2,0.3,0]),
        ):
            packet=deepcopy(self.b);packet[key][sub]=bad
            with self.assertRaises(ValueError):
                _rows_for(packet,f,radius,digest,plan)

    def test_raw_float_rgb_zip_and_uncompressed(self):
        for zip_blocks in (False,True):
            data=synthetic_exr("capture","black",(0.25,0.375,1.5),zip_blocks=zip_blocks,perturb=0.125)
            cap=read_float_capture(data,resolution=64,half_roi=12,glossy=False)
            self.assertAlmostEqual(cap.mean[0],0.25+0.125/576)
            self.assertEqual(cap.mean[1:],(0.375,1.5))
            self.assertIn(0.375,cap.roi_rgb[:576])

    def test_wrong_depth_role_color_and_truncated_exr_refused(self):
        for raw,glossy in (
            (synthetic_exr("capture","black",(1,2,3),pixel_type=1),False),
            (synthetic_exr("capture","black",(1,2,3),color="sRGB"),False),
            (synthetic_exr("capture","black",(1,2,3)),True),
            (synthetic_exr("capture","black",(1,2,3))[:-1],False),
        ):
            with self.assertRaises(ValueError):
                read_float_capture(raw,resolution=64,half_roi=12,glossy=glossy)

    def test_recomputed_means_reject_equal_offset_forgery(self):
        case=next(capture_plan());key=case_id(case);packet=deepcopy(self.a)
        with tempfile.TemporaryDirectory() as tmp:
            folder=Path(tmp);row=raw_case(folder,packet,case)
            measured,_,count=verify_artifacts(packet,folder,{key:case})
            self.assertEqual(count,6);self.assertEqual(measured[key]["black"],row["black"])
            for role in ("black","white"):
                row[role]=[v+0.4 for v in row[role]]
            with self.assertRaisesRegex(ValueError,"declared RGB differs"):
                verify_artifacts(packet,folder,{key:case})

    def test_raw_role_path_and_rehashed_wrong_seed_refused(self):
        case=next(capture_plan());key=case_id(case);packet=deepcopy(self.a)
        with tempfile.TemporaryDirectory() as tmp:
            folder=Path(tmp);row=raw_case(folder,packet,case)
            old=row["files"]["black"];row["files"]["black"]=row["files"]["white"]
            with self.assertRaisesRegex(ValueError,"role/pose binding"):
                verify_artifacts(packet,folder,{key:case})
            row["files"]["black"]=old
            # Retain bytes/digests but lie about seed; native stamp must refuse.
            packet["seed"]=999
            with self.assertRaisesRegex(ValueError,"native EXR scene"):
                verify_artifacts(packet,folder,{key:case})

    def test_pixel_only_repeat_refuses_relabelled_identical_output(self):
        def capture(stamp,change):
            raw=synthetic_exr(stamp,"glossy_direct_black",(0.1,0.2,0.4),perturb=change)
            return read_float_capture(raw,resolution=64,half_roi=12,glossy=True)
        a,b=capture("seed1",0),capture("seed2",0)
        self.assertNotEqual(a.header,b.header)
        with self.assertRaisesRegex(ValueError,"stochastic EXR pixels"):
            verify_independent_sample(a,b,"seed")
        self.assertGreater(verify_independent_sample(a,capture("seed2",0.001),"seed"),1e-7)


if __name__=="__main__":
    unittest.main()
