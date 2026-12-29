"""Optional #102 studio artifact consumer; no Blender source scenes required."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
from pathlib import Path

import numpy as np

from highlight_profiles import LANDMARKS, LegTrack, measure_leg_profiles

RIGS = ("strip", "broad", "rim")
BUILD = "02f0899d78e3"


def checked_file(path, expected, *, root=None):
    if not isinstance(expected,str) or not re.fullmatch("[0-9a-f]{64}",expected) or path.is_symlink():
        raise ValueError(f"Unbound reference studio file: {path.name}")
    if root is not None and path.resolve(strict=True) != root/path.relative_to(root):
        raise ValueError(f"Linked reference studio artifact: {path.name}")
    with path.open("rb") as f:
        if hashlib.file_digest(f,"sha256").hexdigest() != expected:
            raise ValueError(f"Reference studio file hash mismatch: {path.name}")
    return path


def canonical_sha(value):
    return hashlib.sha256(json.dumps(value,sort_keys=True,separators=(",",":"),allow_nan=False).encode()).hexdigest()


def bound_meta(root, expected_manifest):
    manifest = checked_file(root/"manifest.json", expected_manifest, root=root)
    meta = json.loads(manifest.read_text(encoding="utf8"))
    if (meta.get("schema") != "reachin.reference-studio.v1" or meta.get("status") != "complete"
            or meta.get("orient") != "top-left pixel centers" or meta.get("blender") != "5.3.0"
            or meta.get("build") != BUILD or meta.get("device") != "Cycles CPU"
            or type(meta.get("seed")) is not int or not 0 <= meta["seed"] < 2**30
            or type(meta.get("samples")) is not int or not 1 <= meta["samples"] <= 1024):
        raise ValueError("Unsupported or incomplete #102 studio capture contract")
    stage_path = root/"stage.json"
    if stage_path.is_symlink():
        raise ValueError("Linked reference studio stage")
    stage = json.loads(stage_path.read_text(encoding="utf8"))
    if canonical_sha(stage)!=meta.get("fixed_stage_sha256"):
        raise ValueError("Reference studio stage identity mismatch")
    return meta


def observations_for_rig(meta, rig):
    rows = [row for row in meta["observations"] if row["rig"] == rig]
    by_lane = {row["lane"]: row for row in rows}
    if len(rows) != len(by_lane):
        raise ValueError(f"Duplicate studio lanes for {rig}")
    if not {"bare","native","repeat"} <= by_lane.keys() or rig not in meta["lights"]:
        raise ValueError(f"{rig} requires exact bare/native/repeat trio and light receipt")
    raw_hashes = set()
    for lane in ("bare","native","repeat","material"):
        if lane not in by_lane:
            continue
        item = by_lane[lane]
        expected_source = "material" if lane == "material" else "native"
        expected_seed = meta["seed"] + (lane == "repeat")
        if (item["path"] != f"{rig}-{lane}" or item["source"] != expected_source
                or item["seed"] != expected_seed or expected_source not in meta["materials"]):
            raise ValueError(f"Unexpected {rig}-{lane} provenance")
        sha = item["files_sha256"].get("passes.exr")
        if sha in raw_hashes:
            raise ValueError(f"Duplicated EXR identity for {rig}-{lane}")
        raw_hashes.add(sha)
    return by_lane


def role_note(meta, item, rig, lane):
    material = meta["materials"][item["source"]]
    role = item.get("role")
    if not isinstance(role,dict):
        raise ValueError(f"Missing EXR role for {rig}-{lane}")
    shadows = role.get("skirt_shadows")
    if not isinstance(shadows,dict) or not shadows or not all(val is True for val in shadows.values()):
        raise ValueError(f"Unexpected shadow state for {rig}-{lane}")
    expected = {"sample":meta["sample"], "rig":rig, "lane":lane,
                "stage":meta["fixed_stage_sha256"], "mask_sha256":meta["first_hit_sha256"],
                "material_source":item["source"],
                "material_sha256":material["rendered_material_graph_sha256"],
                "recipe_sha256":material["effective_recipe_sha256"],
                "blend_sha256":material["blend_sha256"],
                "light_sha256":canonical_sha(meta["lights"][rig]),
                "garment_hidden":lane=="bare", "skirt_shadows":shadows,
                "seed":item["seed"], "samples":meta["samples"]}
    if role != expected or role.get("garment_hidden") is not (lane=="bare"):
        raise ValueError(f"EXR role disagrees with manifest for {rig}-{lane}")
    return "reachin.reference-studio.v1:"+canonical_sha(role)


def verify_exr_header(header, expected_note, samples):
    if expected_note is not None and (header.get("Note")!=expected_note
            or str(header.get("cycles.ViewLayer.samples"))!=str(samples)):
        raise ValueError("EXR capture Note or actual Cycles sample count differs")


def scene_exr(path, *, expected_note=None, samples=None, include_components=False):
    import OpenEXR

    exr = OpenEXR.File(str(path),separate_channels=True)
    ch = exr.channels()
    header = exr.header()
    verify_exr_header(header, expected_note, samples)
    window = header["dataWindow"]
    if tuple(window[0]) != (0,0) or not np.array_equal(window,header["displayWindow"]):
        raise ValueError("Cropped EXR windows are not aligned to first-hit pixel centers")

    def rgb(base):
        values = np.stack([ch[f"ViewLayer.{base}.{c}"].pixels for c in "RGB"],axis=-1)
        if values.dtype != np.float32 or not np.isfinite(values).all():
            raise ValueError("Studio must retain finite float32 render passes")
        return np.ascontiguousarray(values[::-1])

    # Render passes store the direct intensity without the Glossy Color factor.
    # Multiplication is a compositing diagnostic, not a fibre-only measurement.
    direct, color = rgb("Glossy Direct"), rgb("Glossy Color")
    result = {"glossy":direct*color,"combined":rgb("Combined")}
    if include_components:
        result.update(glossy_direct=direct,glossy_color=color)
    return result


def regional_track(side, region, paired, side_id):
    h=side.shape[0]
    anchors=[]
    for j,label in enumerate(LANDMARKS,1):
        y,x=np.where((side==side_id)&(region==j)&paired)
        if len(x)<8:
            if label=="instep":
                break
            raise ValueError(f"Insufficient paired-pixel coverage for side {side_id} {label}")
        choose=int(np.argmin((x-np.median(x))**2+(y-np.median(y))**2))
        anchors.append((float(x[choose]),float(h-1-y[choose])))
    return LegTrack(side_id,tuple(anchors))


def analyze(root, rigs, expected_manifest, *, allow_legacy_unstamped=False):
    root = root.resolve(strict=True)
    meta = bound_meta(root, expected_manifest)
    mask_file = checked_file(root/"first-hit.npz",meta.get("first_hit_sha256"),root=root)
    with np.load(mask_file,allow_pickle=False) as data:
        side,zone,paired=data["side"],data["region"],data["paired_skin"]
    if side.shape!=zone.shape or side.shape!=paired.shape or paired.dtype.kind!="b":
        raise ValueError("Reference studio masks do not share one pixel grid")
    tracks = {name:regional_track(side,zone,paired,idx) for name,idx in (("left",1),("right",2))}
    receipt_status = {bool("role" in row) for row in meta["observations"]}
    legacy = receipt_status == {False}
    if receipt_status != {True} and not (legacy and allow_legacy_unstamped):
        raise ValueError("Cannot mix role-stamped captures; unstamped legacy requires explicit opt-in")
    result={"sample":meta["sample"],"capture_role_evidence":"legacy_unstamped" if legacy else "verified_exr_note","expected_manifest_sha256":expected_manifest,
            "fixed_stage_sha256":meta["fixed_stage_sha256"],
            "first_hit_sha256":meta["first_hit_sha256"],"anchor_source":"paired regional hit nearest to median pixel",
            "scope":"harmonized descriptive Cycles Glossy Direct × Color, not isolated primary/fiber reflectance",
            "variants_without_independent_seed":"report-only, not eligible for continuity improvement claim",
            "lights":{}}
    for rig in rigs:
        by_lane = observations_for_rig(meta, rig)
        pairs = {}
        for lane in ("bare","native","repeat","material"):
            if lane in by_lane:
                item = by_lane[lane]
                report_file = checked_file(root/item["path"]/"passes.exr",
                                           item["files_sha256"].get("passes.exr"),root=root)
                note = None if legacy else role_note(meta,item,rig,lane)
                pairs[lane] = scene_exr(report_file,expected_note=note,samples=meta["samples"])
        hit = side[::-1] != 0
        if (not np.any(hit) or np.array_equal(pairs["native"]["glossy"][hit], pairs["repeat"]["glossy"][hit])
                or np.array_equal(pairs["native"]["combined"][hit], pairs["bare"]["combined"][hit])):
            raise ValueError(f"{rig} missing measured repeat or bare signal")
        # Keep first hit geometric evidence available rather than incorrectly
        # using volume/opacity of a glass path as the visible garment silhouette.
        ids=side[::-1]
        baseline=measure_leg_profiles(pairs["native"]["glossy"],ids,tracks,
             repeat_rgb=pairs["repeat"]["glossy"],bare_rgb=pairs["bare"]["combined"],direct_glossy_pass=True)
        lanes={"native":baseline}
        if "material" in pairs:
            lanes["material_observation_only"]=measure_leg_profiles(pairs["material"]["glossy"],ids,tracks,
                 bare_rgb=pairs["bare"]["combined"],direct_glossy_pass=True)
        result["lights"][rig]={"source_observations":by_lane,"profiles":lanes}
    return result


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--studio",type=Path,required=True)
    p.add_argument("--rigs",nargs="+",choices=RIGS,default=RIGS)
    p.add_argument("--manifest-sha256",required=True,
                   help="Capture producer's independently retained manifest digest")
    p.add_argument("--allow-legacy-unstamped",action="store_true",
                   help="Measure complete retained v1 captures but label them unqualified for stamped-cohort acceptance")
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    if len(a.rigs)!=len(set(a.rigs)):
        p.error("Duplicate rigs")
    report=analyze(a.studio,a.rigs,a.manifest_sha256,
                   allow_legacy_unstamped=a.allow_legacy_unstamped)
    with a.out.open("x",encoding="utf8") as f:
        json.dump(report,f,indent=2,allow_nan=False)
        f.write("\n")
    print("BLENDER53_STUDIO_HIGHLIGHT_PASS",report["sample"],",".join(a.rigs))


if __name__=="__main__":
    main()
