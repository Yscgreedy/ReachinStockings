"""Private research-use comparator: UBO AppBench stretch nylon mat0412 LLS."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np

FILES = {
    "mat0412.txt": "0404a7c92c0f830b0f33571ddf98985a6fb368b8c7c503be431c0f0339b783ed",
    "mat0412_calibration.mat": "92df271b9a8d5db11834b7e336bd1abecb8a51f24babc01a9968183eec720b4d",
    "mat0412_lls.exr": "20970f136f79011c90aca7d8be83da2e922557d5fcb4623f848dff60801b4640",
    "mat0412_xyz_rot000.exr": "cfdbd66135179c6f71275301e5cdc595b5342034b91e2f6a2c293c5882a2c92b",
}
SOURCE = "https://cg.cs.uni-bonn.de/btf/APPBENCH/html/mat0412.html"
ANGLES = tuple(range(-2,77,6))
ROI_XYWH = (186,113,140,70)


def angular_profile(angles, observed):
    angle = np.asarray(angles, dtype=np.float64)
    raw = np.asarray(observed, dtype=np.float64)
    if len(raw) < 5 or angle.shape != raw.shape or not np.isfinite(raw).all() or not np.all(np.diff(angle) > 0):
        raise ValueError("Angular curve must contain at least five ordered finite observations")
    baseline = np.interp(angle, angle[[0,-1]], raw[[0,-1]])
    excess = raw-baseline
    index = int(np.argmax(excess))
    peak = float(excess[index])
    if peak <= 1e-6:
        return {"status": "no_peak"}
    y = excess/peak
    transitions = np.flatnonzero(np.diff(np.r_[False,y>=0.5,False]))
    if len(transitions) != 2:
        return {"status": "multiple", "unit_excess": y.tolist()}
    a,b = transitions
    if a == 0 or b == len(raw):
        return {"status": "clipped", "unit_excess": y.tolist()}

    def cross(k):
        return float(angle[k-1]+(angle[k]-angle[k-1])*(0.5-y[k-1])/(y[k]-y[k-1]))

    return {"status": "single", "peak_sample_deg": float(angle[index]), "fwhm_deg": cross(b)-cross(a),
            "baseline_subtracted_peak": peak, "unit_excess": y.tolist()}


def extract(directory):
    import OpenEXR
    from scipy.io import loadmat

    for name, expected in FILES.items():
        with (directory/name).open("rb") as f:
            if hashlib.file_digest(f,"sha256").hexdigest() != expected:
                raise ValueError(f"Unexpected reference asset identity: {name}")
    meta = loadmat(directory/"mat0412_calibration.mat",simplify_cells=True)
    if tuple(meta["llsAnglesDegrees"]) != ANGLES:
        raise ValueError("Unexpected scanner angle axis")
    x,y,w,h = ROI_XYWH
    roi = np.s_[y:y+h,x:x+w]
    lls = OpenEXR.File(str(directory/"mat0412_lls.exr"),separate_channels=True).channels()
    coords = OpenEXR.File(str(directory/"mat0412_xyz_rot000.exr"),separate_channels=True).channels()
    xyz = np.stack([coords[f"{k}_rot000"].pixels[roi] for k in "xyz"],axis=-1).reshape(-1,3).astype(np.float64)
    if xyz.shape != (w*h,3) or not np.isfinite(xyz).all():
        raise ValueError("Invalid scanner XYZ map")
    center = np.median(xyz,axis=0)
    _, _, v = np.linalg.svd(xyz-center,full_matrices=False)
    normal = v[-1] if v[-1,2] > 0 else -v[-1]
    curves = {}
    for rot in ("rot000","rot090"):
        scanned = []
        fields = [lls[f"lls_cv02_lls01_la{a:05.2f}_{rot}"].pixels[roi] for a in ANGLES]
        if any(p.shape != (h,w) or not np.isfinite(p).all() for p in fields):
            raise ValueError("Incomplete scanner EXR ROI")
        # A negative sample is scanner-marked occlusion. Compare *the same*
        # pixels at every angle rather than let invalid data move the peak.
        common = np.all(np.stack(fields)>=0,axis=0)
        if int(common.sum()) < int(0.95*w*h):
            raise ValueError("Insufficient common scanner ROI coverage")
        for p in fields:
            scanned.append(float(np.median(p[common])))
        corners = meta[rot]["llsCorners"]
        if corners.shape != (3,4,len(ANGLES)) or not np.isfinite(corners).all():
            raise ValueError("Unexpected finite area light geometry")
        curves[rot] = {"common_roi_pixels": int(common.sum()),"panchromatic_medians": scanned,
                       "view_position_mm": meta[rot]["cv02"].tolist(),
                       "lls_corners_mm": np.transpose(corners,(2,1,0)).tolist(),
                       "shape": angular_profile(ANGLES,scanned)}
    return {"source":SOURCE, "research_only_no_raw_redistribution":True,
            "sample":"AppBench mat0412 stretch nylon, low gloss preset",
            "sha256": FILES,"scope": "measured rigid planar textile reflectance; no hosiery fit, BTDF, or exact fiber identity",
            "angles_deg_lls": ANGLES, "roi_top_left_xywh": ROI_XYWH,
            "roi_center_mm": center.tolist(), "roi_plane_normal": normal.tolist(),
            "roi_plane_rms_mm": float(np.sqrt(np.mean(((xyz-center)@normal)**2))),
            "curves":curves}


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--research-input",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    result=extract(a.research_input)
    with a.out.open("x",encoding="utf-8") as f:
        json.dump(result,f,indent=2,allow_nan=False)
        f.write("\n")
    print("BONN_STRETCH_NYLON_SCANNER_PASS",
          {k:{n:q for n,q in v["shape"].items() if n!="unit_excess"} for k,v in result["curves"].items()})


if __name__=="__main__":
    main()
