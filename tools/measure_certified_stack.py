"""Read the actual Float32 linear stack/ablation renders; no display transform."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import numpy as np
import OpenEXR

from stack253_fixture import LEGACY_RAW_SHA256, note_binding, strict_json, validate_identity

VIEWS = ("front", "back")
SEEDS = (23, 61)
ROLES = ("bare", "inner", "outer", "both", "swap", "limited", "restore")
# Frozen full pixel index sets from ordered BVH intersections in the two pinned cameras.
ROI_SHA256 = {"front": "155488d35ee6ba7b0c2049c78a8f9df9aa8b942163e69a6056b49c819b8eadcf",
              "back": "aa7b94e3bb0bbc98e45ed0f5abc97fb4f01c56ad83695de34a059717afc1a85c"}


def read_frame(path, expected_note, sha):
    if hashlib.sha256(path.read_bytes()).hexdigest() != sha:
        raise ValueError("Render digest mismatch")
    with OpenEXR.File(str(path),separate_channels=True) as f:
        header = f.header()
        if (len(f.parts) != 1 or header.get("Software") != "Blender 5.3.0"
            or [v for k,v in header.items() if k.startswith("cycles.") and k.endswith(".samples")] != ["64"]):
            raise ValueError("Unexpected render host or sampling")
        if header.get("Note") != expected_note:
            raise ValueError("Render role, seed, or source mismatch")
        rgb = np.stack([f.channels()[k].pixels for k in "RGB"],axis=-1)
        if rgb.shape!=(144,112,3) or rgb.dtype != np.float32 or not np.isfinite(rgb).all():
            raise ValueError("Expected finite scene-linear RGB float32")
        return rgb.astype(np.float64)


def measure(directory, source_sha, fixture_raw_sha=None):
    data = strict_json((directory / "manifest.json").read_text(encoding="utf8"))
    source = data["file_sha256"]
    schema = data["schema"]
    actual_raw = data["fixture_sha256"]
    if (source != source_sha or not re.fullmatch("[0-9a-f]{64}", source)
        or (data["width"], data["height"]) != (112, 144)):
        raise ValueError("Wrong fixture or scope")
    if schema == "stack253/native/2":
        identity = validate_identity(data.get("fixture_identity"))
        if fixture_raw_sha != actual_raw or actual_raw != identity["raw_sha256"]:
            raise ValueError("Wrong independently pinned raw fixture SHA-256")
    elif (schema == "stack253/native/1" and actual_raw == LEGACY_RAW_SHA256
          and fixture_raw_sha in (None, LEGACY_RAW_SHA256) and "fixture_identity" not in data):
        identity = None
    else:
        raise ValueError("Wrong fixture or scope")
    allowed={(v,s,r) for v in VIEWS for s in SEEDS for r in ROLES}
    allowed.update((v,23,"relink") for v in VIEWS)
    allowed.add(("back",23,"removed"))
    frames={}
    for item in data["frames"]:
        key=item["view"],item["seed"],item["role"]
        if key not in allowed or key in frames: raise ValueError("Unexpected or duplicate role")
        v,s,r=key
        name=f"{v}-{s}-{r}.exr"
        note = note_binding(schema, source, identity, v, s, r)
        if item["name"]!=name or item["note"]!=note: raise ValueError("Wrong frame binding")
        frames[key]=read_frame(directory/name,note,item["sha256"])
    if set(frames) != allowed:
        raise ValueError("Missing observation")
    if set(data["roi_indices"]) != set(VIEWS):
        raise ValueError("Unexpected views in the two-layer camera rays")
    out = {}
    for view in VIEWS:
        mask=data["roi_indices"][view]
        if hashlib.sha256(json.dumps(mask,separators=(",",":")).encode()).hexdigest() != ROI_SHA256[view]:
            raise ValueError("Wrong actual two-layer camera rays")
        indices=np.array(mask)
        if (indices.ndim!=1 or indices.dtype.kind not in "iu" or len(indices)<100
            or len(set(indices))!=len(indices) or np.min(indices)<0 or np.max(indices)>=112*144):
            raise ValueError("Invalid visible two-piece region")
        def roi(s,r):
            return frames[view,s,r].reshape(-1,3)[indices]
        def observations(r,s):
            # Repeatability of *coherent ROI-average* response; not a pointwise error bound.
            return roi(s,r).mean(axis=0)
        for role in ROLES:
            if np.max(np.abs(roi(SEEDS[0],role)-roi(SEEDS[1],role))) < 1e-5:
                raise ValueError(f"{view}/{role}: duplicate/indistinguishable stochastic evidence")
        rows={}
        for role in ("inner","outer","bare","swap","limited"):
            effects=np.array([observations(role,s)-observations("both",s) for s in SEEDS])
            signal=float(np.max(np.abs(effects.mean(axis=0))))
            replicate_error=float(np.max(np.abs(effects[0]-effects[1])))
            luma = effects @ np.array([.2126,.7152,.0722])
            if (role in {"inner","swap","limited"} and np.any(luma >= 0)
                or role == "outer" and np.any(luma <= 0)):
                raise ValueError(f"{view}/{role}: wrong direction for the frozen color/visibility control")
            if signal < max(.002,3*replicate_error):
                raise ValueError(f"{view}/{role}: response not separated from paired seed noise: {signal}/{replicate_error}")
            rows[role]={"mean_delta_rgb":effects.mean(axis=0).tolist(),"paired_seed_spread":replicate_error}
        restored=max(np.max(np.abs(frames[view,s,"restore"]-frames[view,s,"both"])) for s in SEEDS)
        relink=np.max(np.abs(frames[view,23,"both"]-frames[view,23,"relink"]))
        if restored != 0 or relink != 0: raise ValueError("Restore/relink differs from baseline")
        out[view]={"visible_rays":len(indices),"restored_max":float(restored),"relink_max":float(relink),
                   "controls":rows}
    deleted=float(np.max(np.abs(frames["back",23,"removed"]-frames["back",23,"inner"])))
    if deleted != 0: raise ValueError("Removing outer changed inner-only result")
    result = {"file_sha256": source, "fixture_sha256": actual_raw, "views": out,
              "removed_outer_max": deleted, "exrs": len(frames)}
    if identity is not None:
        result["fixture_identity"] = identity
    return result


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("directory",type=Path)
    p.add_argument("--blend-sha256",required=True,help="Independent digest of the saved source .blend")
    p.add_argument("--fixture-raw-sha256", help="Independent raw source digest (required for v2)")
    args=p.parse_args()
    print(json.dumps(measure(args.directory,args.blend_sha256,args.fixture_raw_sha256),indent=2,sort_keys=True,allow_nan=False))
