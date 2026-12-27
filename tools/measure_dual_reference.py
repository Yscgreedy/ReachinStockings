"""#102A: stage reconstruction and strict paired-ROI observation format, renderer independent."""
from __future__ import annotations
import argparse
import hashlib
import json
import math
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCENE = ROOT / "validation/dual-reference-v1/scene.json"
HOSTS = ("studio", "blender_cycles", "unreal")
STATUS = ("observed", "not_run", "unsupported", "failed")
FAILURES = ("data", "mapping", "render", "scene")
NAMES = ("thigh", "knee", "calf", "ankle", "skirt_shadow")
LUMA = (.2126, .7152, .0722)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",",":"),allow_nan=False).encode()).hexdigest()


def load_scene():
    f = json.loads(SCENE.read_text())
    assert f["schema"] == "reachin.dual-reference-scene.v1"
    for s in f["samples"]:
        if sha(ROOT/s["body"]["path"]) != s["body"]["sha256"]:
            raise ValueError("frozen body SHA mismatch")
    if sha(ROOT/f["recipe_base"]["path"]) != f["recipe_base"]["sha256"]:
        raise ValueError("frozen base recipe SHA mismatch")
    return f, sha(SCENE)


def make_recipes(out):
    fixture,_ = load_scene()
    out.mkdir(parents=True,exist_ok=False)
    for sample in fixture["samples"]:
        base = json.loads((ROOT/fixture["recipe_base"]["path"]).read_text())
        for section, values in sample["recipe_patch"].items():
            base[section].update(values)
        base["pose"].update({"preset":"a_pose","knee_bend":0.0,"hip_shift":0.0,"heel_arch":0.0,"animate_walk":False,
                            "mannequin":"cc0_female_generic" if sample["id"]=="MIST55D" else "cc0_female_standard"})
        # Only material input. The adapter must select the explicit neutral body,
        # then apply the separate authored pose warp; never imply cloth fit.
        (out/(sample["id"]+".rsk.json")).write_text(json.dumps(base,indent=2)+"\n")
        if sample["id"]=="MIST55D":
            base["export"]["export_lods"]=False
            (out/(sample["id"]+"-lod0-workaround.rsk.json")).write_text(json.dumps(base,indent=2)+"\n")


def hexsha(v):
    return isinstance(v,str) and len(v)==64 and all(x in "0123456789abcdef" for x in v)


def luma(v):
    return sum(x*w for x,w in zip(v,LUMA))


def percentile(x,p):
    s=sorted(x)
    k=(len(s)-1)*p
    lo=int(k); hi=min(len(s)-1,lo+1)
    return s[lo]+(s[hi]-s[lo])*(k-lo)


def width(profile):
    # Local profile minimum is a descriptive baseline, not a pure specular term.
    if len(profile)<3 or any(v is None for v in profile):
        return None
    peak=max(range(len(profile)),key=profile.__getitem__)
    half=(min(profile)+profile[peak])/2
    if profile[peak]-min(profile)<1e-8:
        return None
    left=next((i for i in range(peak-1,-1,-1) if profile[i]<half),None)
    right=next((i for i in range(peak+1,len(profile)) if profile[i]<half),None)
    if left is None or right is None:
        return None
    def crossing(a,b):
        return a+(b-a)*(half-profile[a])/(profile[b]-profile[a])
    return crossing(right-1,right)-crossing(left,left+1)


def highlight_rows(lum, mask, w, h):
    """Describe contiguous half-height bands on each masked scanline, in ROI pixels."""
    rows = []
    for y in range(h):
        xs = [x for x in range(w) if mask[y*w+x]]
        row = {"y": y, "status": "insufficient"}
        rows.append(row)
        if len(xs) < 3 or xs[-1] - xs[0] + 1 != len(xs):
            continue
        p = [lum[y*w+x] for x in xs]
        base, peak = min(p), max(p)
        row.update(baseline=base, excess=peak-base)
        if peak-base < 1e-8:
            row.update(status="flat")
            continue
        half = (base+peak)/2
        bands = sum(v >= half and (i == 0 or p[i-1] < half) for i, v in enumerate(p))
        row.update(peak_x=xs[p.index(peak)], bands=bands)
        if bands > 1:
            row.update(status="multiple")
        elif p[0] >= half or p[-1] >= half:
            row.update(status="clipped")
        else:
            span = width(p)
            row.update(status="single", fwhm_px=span, fwhm_over_mask_width=span/len(xs))
    gaps = [r["y"] for r in rows if r["status"] != "single"]
    return {"rows": rows, "unresolved_rows": gaps, "single_fraction": 1-len(gaps)/h}


def roi_metrics(roi,size):
    rect=roi.get("rect_xywh")
    if not isinstance(rect,list) or len(rect)!=4 or any(type(v)!=int for v in rect):
        raise ValueError("invalid ROI rect_xywh")
    x,y,w,h=rect
    if min(x,y)<0 or w<=0 or h<=0 or w*h>65536 or x+w>size[0] or y+h>size[1]:
        raise ValueError("ROI out of frame or unbounded")
    if roi.get("name") not in NAMES or not isinstance(roi.get("anchor_id"),str) or not roi["anchor_id"]:
        raise ValueError("missing named anatomical anchor")
    mask=roi.get("anatomy_mask")
    if not isinstance(mask,list) or len(mask)!=w*h or any(type(v)!=bool for v in mask) or sum(mask)<9:
        raise ValueError("invalid or insufficient anatomy mask")
    result={"rect_xywh":rect,"anchor_id":roi["anchor_id"],"mask_sha256":digest(mask),"coverage_count":sum(mask)}
    for domain in ("encoded_rgb8","linear_rgb"):
        raw=roi.get(domain)
        if raw is None:
            result[domain]={"status":"unverified"}
            continue
        if not isinstance(raw,list) or len(raw)!=w*h:
            raise ValueError(f"{domain}: incorrect sample count")
        for value in raw:
            if not isinstance(value,list) or len(value)!=3:
                raise ValueError("expected RGB triplets")
            if domain=="encoded_rgb8":
                if any(type(v)!=int or not 0<=v<=255 for v in value):
                    raise ValueError("expected encoded RGB8")
            elif any(type(v) not in (int,float) or not math.isfinite(v) or v<-.000001 for v in value):
                raise ValueError("expected finite scene linear RGB")
        lum=[luma(v)/(255 if domain=="encoded_rgb8" else 1) for v in raw]
        valid=[v for v,keep in zip(lum,mask) if keep]
        profile=[]
        for i in range(w):
            column=[lum[j*w+i] for j in range(h) if mask[j*w+i]]
            profile.append(statistics.median(column) if column else None)
        result[domain]={"status":"observed","p50":statistics.median(valid),"p95_minus_p50":percentile(valid,.95)-statistics.median(valid),
                        "profile_horizontal":profile,"profile_fwhm_px":width(profile)}
        if domain == "linear_rgb":
            result[domain]["highlight"] = highlight_rows(lum, mask, w, h)
    if all(result[d]["status"]!="observed" for d in ("encoded_rgb8","linear_rgb")):
        raise ValueError("ROI has no measured domain")
    return result


def read_row(row, fixture, sample_lookup):
    status=row["status"]
    if status not in STATUS:
        raise ValueError("invalid lane status")
    if status!="observed":
        if "rois" in row or not isinstance(row.get("reason"),str) or not row["reason"]:
            raise ValueError("non-observed lane requires reason and no pixels")
        if status=="failed" and row.get("failure_class") not in FAILURES:
            raise ValueError("missing data/mapping/render/scene failure class")
        return {"status":status,"reason":row["reason"],"failure_class":row.get("failure_class")}
    provenance=row.get("provenance",{})
    for key in ("source_commit","source_tree","host_version","device","exposure","display_transform","rerun_command","pose_path"):
        if not isinstance(provenance.get(key),str) or not provenance[key]:
            raise ValueError(f"missing provenance {key}")
    for key in ("recipe_sha256","body_sha256","pose_mesh_sha256","stage_sha256","camera_sha256","light_sha256","capture_settings_sha256"):
        if not hexsha(provenance.get(key)):
            raise ValueError(f"missing/invalid provenance {key}")
    if provenance["body_sha256"] != sample_lookup[row["sample"]]["body"]["sha256"]:
        raise ValueError("source body SHA drift")
    if provenance["pose_path"] not in ("neutral","frozen_display_warp","native_posed_fit"):
        raise ValueError("pose path not declared")
    if type(provenance.get("export_lods")) is not bool:
        raise ValueError("missing explicit export_lods")
    if row["sample"]=="MIST55D" and not provenance["export_lods"]:
        original=provenance.get("original_full_lod_attempt")
        if not isinstance(original,dict) or original.get("status") not in ("failed","not_run") or not isinstance(original.get("reason"),str) or not original["reason"]:
            raise ValueError("MIST LOD0 workaround requires separate original full-LOD attempt outcome")
    if row.get("image_size_px")!=sample_lookup[row["sample"]]["image_size_px"]:
        raise ValueError("capture dimensions drift")
    roi_list=row.get("rois",[])
    if len(roi_list)!=len(NAMES) or set(r.get("name") for r in roi_list)!=set(NAMES):
        raise ValueError("required anatomical ROI set incomplete or duplicated")
    rois={r["name"]:roi_metrics(r,row["image_size_px"]) for r in roi_list}
    for domain,art in (("encoded_rgb8","png_sha256"),("linear_rgb","linear_float_sha256")):
        if any(x[domain]["status"]=="observed" for x in rois.values()) and not hexsha(provenance.get(art)):
            raise ValueError(f"missing capture artifact SHA {art}")
    if any(x["linear_rgb"]["status"]=="observed" for x in rois.values()) and provenance.get("linear_encoding")!="scene_linear_rec709":
        raise ValueError("linear domain not explicitly scene-linear Rec709")
    return {"status":"observed","provenance":provenance,"rois":rois}


def summarize(packet):
    fixture,scene_hash=load_scene()
    if packet.get("schema")!="reachin.dual-reference-observations.v1" or packet.get("scene_sha256")!=scene_hash:
        raise ValueError("scene/observation schema or hash mismatch")
    samples={s["id"]:s for s in fixture["samples"]}
    observations={}
    for row in packet.get("lanes",[]):
        key=row.get("host"),row.get("sample"),row.get("lane")
        if key[0] not in HOSTS or key[1] not in samples or key[2] not in fixture["lanes"] or key in observations:
            raise ValueError(f"unexpected/duplicate lane {key}")
        observations[key]=read_row(row,fixture,samples)
    reports=[]
    fixed=("source_commit","source_tree","host_version","device","exposure","display_transform","body_sha256",
           "pose_path","pose_mesh_sha256","stage_sha256","camera_sha256","light_sha256","capture_settings_sha256","export_lods")
    for host in HOSTS:
        for sample in samples:
            base=observations.get((host,sample,"baseline"))
            for lane in fixture["lanes"]:
                row=observations.get((host,sample,lane),{"status":"not_run","reason":"no observation submitted"})
                report={"host":host,"sample":sample,"lane":lane,**row}
                if lane not in ("baseline","near","far") and row["status"]=="observed":
                    if not base or base["status"]!="observed":
                        report["pair_status"]="baseline_unverified"
                    elif any(base["provenance"][k]!=row["provenance"][k] for k in fixed):
                        report["pair_status"]="scene_or_capture_mismatch"
                    else:
                        comparisons={}
                        for label,b in base["rois"].items():
                            t=row["rois"][label]
                            if any(b[k]!=t[k] for k in ("rect_xywh","anchor_id","mask_sha256")):
                                comparisons[label]={"status":"roi_mismatch"}
                                continue
                            diffs={}
                            for d in ("encoded_rgb8","linear_rgb"):
                                p,q=b[d],t[d]
                                diffs[d] = ({"status":"observed","p50_delta_from_baseline":q["p50"]-p["p50"],
                                             "p95_minus_p50_delta":q["p95_minus_p50"]-p["p95_minus_p50"]}
                                            if p["status"]==q["status"]=="observed" else {"status":"unverified"})
                            comparisons[label]=diffs
                        report["pair_status"]="same_host_descriptive_not_transmittance"
                        report["paired_differences"]=comparisons
                reports.append(report)
    return {"schema":"reachin.dual-reference-report.v1","scene_sha256":scene_hash,
            "interpretation":"Only descriptive per-domain and same-host changes. No inferred transmittance or cross-host parity.",
            "lanes":reports}


def compare_reports(old,new):
    fixture,scene_hash=load_scene()
    for report in (old,new):
        if report.get("schema")!="reachin.dual-reference-report.v1" or report.get("scene_sha256")!=scene_hash:
            raise ValueError("report schema/scene mismatch")
    keyset={(h,s["id"],lane) for h in HOSTS for s in fixture["samples"] for lane in fixture["lanes"]}
    def keyed(report):
        rows={}
        for row in report["lanes"]:
            key=row["host"],row["sample"],row["lane"]
            if key in rows or key not in keyset:
                raise ValueError("duplicate/unexpected archived lane")
            rows[key]=row
        if set(rows)!=keyset:
            raise ValueError("archived report incomplete")
        return rows
    a,b=keyed(old),keyed(new)
    cfg=fixture["provisional_comparison_tolerance"]
    rows=[]
    keys=("host_version","device","display_transform","exposure","recipe_sha256","body_sha256",
          "pose_path","pose_mesh_sha256","stage_sha256","camera_sha256","light_sha256","capture_settings_sha256","export_lods")
    for key in sorted(keyset):
        x,y=a[key],b[key]
        result={"host":key[0],"sample":key[1],"lane":key[2],"status":"unverified","old_status":x["status"],"new_status":y["status"]}
        if x["status"]==y["status"]=="observed":
            if any(x["provenance"][k]!=y["provenance"][k] for k in keys):
                result["status"]="scene_or_capture_mismatch"
            else:
                result["status"]="descriptive_changes"
                result["regions"]={}
                for name in NAMES:
                    p,q=x["rois"][name],y["rois"][name]
                    if any(p[k]!=q[k] for k in ("rect_xywh","anchor_id","mask_sha256")):
                        result["regions"][name]={"status":"roi_mismatch"}
                        continue
                    domains={}
                    for d,tol in (("encoded_rgb8",cfg["display_yprime_abs"]),("linear_rgb",cfg["linear_luma_abs"])):
                        u,v=p[d],q[d]
                        if u["status"]!=v["status"] or u["status"]!="observed":
                            domains[d]={"status":"unverified"}
                            continue
                        changes={}
                        for metric,limit in (("p50",tol),("p95_minus_p50",tol),("profile_fwhm_px",cfg["profile_width_px_abs"])):
                            if u[metric] is None or v[metric] is None:
                                changes[metric]={"status":"unverified"}
                            else:
                                delta=v[metric]-u[metric]
                                changes[metric]={"delta":delta,"provisional_abs_budget":limit,
                                                 "status":"investigate" if abs(delta)>limit else "within_provisional_budget"}
                        domains[d]=changes
                    result["regions"][name]=domains
        rows.append(result)
    return {"schema":"reachin.dual-reference-delta.v1","scene_sha256":scene_hash,
            "interpretation":"Provisional per-host change flags, not material-parity acceptance. Review deliberate changes before replacing baseline.","lanes":rows}


def main():
    ap=argparse.ArgumentParser()
    sub=ap.add_subparsers(dest="command",required=True)
    mk=sub.add_parser("make-recipes");mk.add_argument("--out",type=Path,required=True)
    summary=sub.add_parser("summarize");summary.add_argument("observations",type=Path);summary.add_argument("--out",type=Path,required=True)
    compare=sub.add_parser("compare");compare.add_argument("old",type=Path);compare.add_argument("new",type=Path);compare.add_argument("--out",type=Path,required=True)
    args=ap.parse_args()
    try:
        if args.command=="make-recipes":
            make_recipes(args.out)
        else:
            result=(summarize(json.loads(args.observations.read_text())) if args.command=="summarize"
                    else compare_reports(json.loads(args.old.read_text()),json.loads(args.new.read_text())))
            with args.out.open("x",encoding="utf-8") as f:
                json.dump(result,f,indent=2,allow_nan=False);f.write("\n")
    except (KeyError,ValueError,TypeError,OSError) as e:
        ap.exit(1,f"invalid observation or output: {e}\n")


if __name__=="__main__":
    main()
