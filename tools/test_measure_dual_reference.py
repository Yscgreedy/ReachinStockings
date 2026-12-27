import copy
import unittest
import measure_dual_reference as m


def observed(lane, delta=0):
    f,d=m.load_scene()
    s=f["samples"][0]
    p={k:"a"*64 for k in ("recipe_sha256","body_sha256","pose_mesh_sha256","stage_sha256","camera_sha256","light_sha256","capture_settings_sha256","linear_float_sha256","png_sha256")}
    p.update(body_sha256=s["body"]["sha256"],linear_encoding="scene_linear_rec709",export_lods=True,pose_path="frozen_display_warp")
    p.update({k:"fixture" for k in ("source_commit","source_tree","host_version","device","exposure","display_transform","rerun_command")})
    rois=[{"name":n,"anchor_id":"near_"+n,"rect_xywh":[10,10+i*11,5,5],"anatomy_mask":[True]*25,
           "encoded_rgb8":[[v+delta]*3 for v in [40,50,80,50,40]*5],"linear_rgb":[[v/1000]*3 for v in [40,50,80,50,40]*5]}
           for i,n in enumerate(m.NAMES)]
    return {"host":"blender_cycles","sample":s["id"],"lane":lane,"status":"observed","provenance":p,"image_size_px":s["image_size_px"],"rois":rois}


def packet(*rows):
    _,d=m.load_scene()
    return {"schema":"reachin.dual-reference-observations.v1","scene_sha256":d,"lanes":list(rows)}


class TestDual(unittest.TestCase):
    def test_highlight_rows(self):
        rows = [[1, 2, 5, 2, 1], [1]*5, [5, 2, 1, 1, 1], [1, 5, 1, 5, 1], [1]*5]
        out = m.highlight_rows(sum(rows, []), [True]*22+[False, True, True], 5, 5)
        self.assertEqual([r["status"] for r in out["rows"]],
                         ["single", "flat", "clipped", "multiple", "insufficient"])
        first = out["rows"][0]
        self.assertEqual((first["excess"], first["peak_x"]), (4, 2))
        self.assertAlmostEqual(first["fwhm_px"], 4/3)
        self.assertAlmostEqual(first["fwhm_over_mask_width"], 4/15)
        self.assertEqual(out["unresolved_rows"], [1, 2, 3, 4])

    def test_pair_and_missing(self):
        report=m.summarize(packet(observed("baseline"),observed("bare",8)))
        lane=next(r for r in report["lanes"] if r["host"]=="blender_cycles" and r["sample"]=="CHARCOAL82D" and r["lane"]=="bare")
        self.assertEqual(lane["pair_status"],"same_host_descriptive_not_transmittance")
        self.assertAlmostEqual(lane["paired_differences"]["thigh"]["encoded_rgb8"]["p50_delta_from_baseline"],8/255)
        self.assertEqual(lane["paired_differences"]["thigh"]["linear_rgb"]["p50_delta_from_baseline"],0)
        self.assertEqual(len(report["lanes"]),48)
        self.assertEqual(sum(r["status"]=="not_run" for r in report["lanes"]),46)

    def test_failures_and_roi_drift(self):
        base,bare=observed("baseline"),observed("bare")
        bare["rois"][0]["anchor_id"]="different"
        report=m.summarize(packet(base,bare,{"host":"unreal","sample":"MIST55D","lane":"baseline","status":"failed","reason":"test","failure_class":"data"}))
        lane=next(x for x in report["lanes"] if x["host"]=="blender_cycles" and x["sample"]=="CHARCOAL82D" and x["lane"]=="bare")
        self.assertEqual(lane["paired_differences"]["thigh"]["status"],"roi_mismatch")
        self.assertEqual(sum(x["status"]=="failed" for x in report["lanes"]),1)

    def test_invalid(self):
        mutations=[lambda r:r["rois"][0]["linear_rgb"].__setitem__(0,[float("nan"),0,0]),
                   lambda r:r["rois"][0].update(rect_xywh=[0,0,900,900]),
                   lambda r:r["rois"].pop(),
                   lambda r:r["provenance"].update(linear_encoding="sRGB"),
                   lambda r:r["provenance"].update(body_sha256="b"*64),
                   lambda r:r["rois"][0].update(anatomy_mask=[False]*25)]
        for mutation in mutations:
            r=observed("baseline")
            mutation(r)
            with self.assertRaises(ValueError):m.summarize(packet(r))
        r=observed("baseline")
        with self.assertRaises(ValueError):m.summarize(packet(r,copy.deepcopy(r)))

    def test_baseline_update(self):
        a=m.summarize(packet(observed("baseline")))
        b=m.summarize(packet(observed("baseline",8)))
        out=m.compare_reports(a,b)
        lane=next(r for r in out["lanes"] if r["status"]=="descriptive_changes")
        self.assertEqual(lane["regions"]["thigh"]["encoded_rgb8"]["p50"]["status"],"investigate")
        self.assertEqual(lane["regions"]["thigh"]["linear_rgb"]["p50"]["status"],"within_provisional_budget")
        changed=observed("baseline",8)
        changed["provenance"]["camera_sha256"]="b"*64
        out=m.compare_reports(a,m.summarize(packet(changed)))
        self.assertEqual(sum(r["status"]=="scene_or_capture_mismatch" for r in out["lanes"]),1)

    def test_width(self):
        self.assertAlmostEqual(m.width([0,1,2,1,0]),2)
        self.assertIsNone(m.width([2,1,0]))
        self.assertIsNone(m.width([1,1,1]))


if __name__=="__main__":unittest.main()
