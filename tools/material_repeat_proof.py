"""Read-only verification of a separately captured #95 material-repeat supplement."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np

from highlight_profiles import measure_leg_profiles
from measure_reference_studio_highlights import (
    bound_meta,
    canonical_sha,
    checked_file,
    observations_for_rig,
    regional_track,
    role_note,
    scene_exr,
)

SCHEMA = "reachin.reference-studio.material-repeat.v1"
RIG = "strip"
SUPPLEMENT_LANES = ("material_replay", "material_repeat")
READBACK_CHANNELS = ("Combined", "Glossy Direct", "Glossy Color")


def expected_roles(meta, source_manifest_sha256):
    material = observations_for_rig(meta, RIG).get("material")
    if material is None:
        raise ValueError("Source studio has no tagged material lane")
    role_note(meta, material, RIG, "material")
    return {
        lane: material["role"] | {
            "lane": lane,
            "seed": meta["seed"] + index,
            "source_studio_manifest_sha256": source_manifest_sha256,
            "source_material_passes_sha256": material["files_sha256"]["passes.exr"],
        }
        for index, lane in enumerate(SUPPLEMENT_LANES)
    }


def supplement_note(role):
    return SCHEMA + ":" + canonical_sha(role)


def supplement_rows(packet, meta, source_manifest_sha256):
    if (packet.get("schema") != SCHEMA or packet.get("status") != "complete"
            or packet.get("source_studio_manifest_sha256") != source_manifest_sha256
            or packet.get("source_stage_sha256") != meta["fixed_stage_sha256"]
            or packet.get("source_mask_sha256") != meta["first_hit_sha256"]
            or packet.get("source_runner_files") != meta["runner_files"]):
        raise ValueError("Supplement does not belong to the exact source studio")
    rows = packet.get("observations", [])
    by_lane = {row["lane"]: row for row in rows}
    roles = expected_roles(meta, source_manifest_sha256)
    if len(rows) != 2 or set(by_lane) != set(roles):
        raise ValueError("Supplement requires exactly replay and independent repeat")
    hashes = []
    for lane, role in roles.items():
        row = by_lane[lane]
        if row["role"] != role or row["path"] != "strip-" + lane:
            raise ValueError("Supplement role, source, lighting or seed mismatch")
        hashes.append(row["files_sha256"].get("passes.exr"))
    if len(set(hashes)) != 2:
        raise ValueError("Duplicated EXR identities in repeat supplement")
    return by_lane


def scene_channels(path, note, samples):
    # Retain components separately; matching the product alone would not prove
    # matching Glossy Direct and Glossy Color source channels.
    frame = scene_exr(path, expected_note=note, samples=samples, include_components=True)
    if not all(np.isfinite(array).all() for array in frame.values()):
        raise ValueError("Nonfinite rendered channel")
    return frame


def exact_raw_replay(original, replay):
    for key in ("combined", "glossy_direct", "glossy_color"):
        if original[key].dtype != np.float32 or replay[key].dtype != np.float32:
            raise ValueError("Expected exact float32 raw pass arrays")
        if not np.array_equal(original[key], replay[key]):
            raise ValueError(f"Material same-seed replay differs in raw {key}")
    return dict.fromkeys(READBACK_CHANNELS, 0.0)


def verify_repeat_signal(before, after, hit, label):
    if before["glossy"].shape != after["glossy"].shape or before["glossy"].shape[:2] != hit.shape:
        raise ValueError(f"{label} repeat dimensions differ")
    a, b = before["glossy"][hit], after["glossy"][hit]
    if not len(a) or np.array_equal(a, b):
        raise ValueError(f"{label} missing independent decoded repeat signal")
    return float(np.quantile(np.abs(a-b), .95))


def analyze(studio, supplement, source_manifest_sha256, expected_supplement_sha256):
    studio = studio.resolve(strict=True)
    supplement = supplement.resolve(strict=True)
    meta = bound_meta(studio, source_manifest_sha256)
    packet = json.loads(checked_file(supplement/"manifest.json",
        expected_supplement_sha256, root=supplement).read_text(encoding="utf8"))
    rows = supplement_rows(packet, meta, source_manifest_sha256)
    native = observations_for_rig(meta, RIG)
    source_frames = {}
    for lane in ("bare", "native", "repeat", "material"):
        row = native[lane]
        source_frames[lane] = scene_channels(
            checked_file(studio/row["path"]/"passes.exr",row["files_sha256"]["passes.exr"],root=studio),
            role_note(meta,row,RIG,lane),meta["samples"])
    candidates = {
        lane: scene_channels(
            checked_file(supplement/row["path"]/"passes.exr",row["files_sha256"]["passes.exr"],root=supplement),
            supplement_note(row["role"]),meta["samples"])
        for lane, row in rows.items()
    }
    exact = exact_raw_replay(source_frames["material"], candidates["material_replay"])
    with np.load(checked_file(studio/"first-hit.npz",meta["first_hit_sha256"],root=studio),allow_pickle=False) as arrays:
        side, region, paired = arrays["side"], arrays["region"], arrays["paired_skin"]
    if side.shape != region.shape or side.shape != paired.shape or paired.dtype.kind != "b":
        raise ValueError("Source first-hit masks differ")
    ids=side[::-1]
    hit=ids != 0
    noise_native=verify_repeat_signal(source_frames["native"],source_frames["repeat"],hit,"Native")
    noise_material=verify_repeat_signal(candidates["material_replay"],candidates["material_repeat"],hit,"Material")
    if np.array_equal(source_frames["bare"]["combined"][hit],source_frames["native"]["combined"][hit]):
        raise ValueError("Missing source bare control")
    tracks = {k:regional_track(side,region,paired,i) for k,i in (("left",1),("right",2))}
    profiles={}
    for label, first, repeat in (
            ("native",source_frames["native"],source_frames["repeat"]),
            ("material",candidates["material_replay"],candidates["material_repeat"])):
        profiles[label]=measure_leg_profiles(first["glossy"],ids,tracks,
            repeat_rgb=repeat["glossy"],bare_rgb=source_frames["bare"]["combined"],direct_glossy_pass=True)
    return {"schema":SCHEMA,"sample":meta["sample"],"rig":RIG,
            "source_studio_manifest_sha256":source_manifest_sha256,
            "source_stage_sha256":meta["fixed_stage_sha256"],
            "source_mask_sha256":meta["first_hit_sha256"],
            "supplement_manifest_sha256":expected_supplement_sha256,
            "source_material_role":native["material"]["role"],
            "native_pair_passes_sha256":[native[k]["files_sha256"]["passes.exr"] for k in ("native","repeat")],
            "supplement_observations":rows,"same_seed_material_replay_raw_max_delta":exact,
            "decoded_repeat_difference_abs_p95":{"native":noise_native,"material":noise_material},
            "scope":"Cycles glossy pass continuity; no physical fibre separation or calibration",
            "profiles":profiles}


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--studio",type=Path,required=True)
    p.add_argument("--studio-manifest-sha256",required=True)
    p.add_argument("--supplement",type=Path,required=True)
    p.add_argument("--supplement-manifest-sha256",required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    report=analyze(a.studio,a.supplement,a.studio_manifest_sha256,a.supplement_manifest_sha256)
    with a.out.open("x",encoding="utf8") as file:
        json.dump(report,file,indent=2,allow_nan=False)
        file.write("\n")
    print("BLENDER53_MATERIAL_REPEAT_PROOF_PASS",report["sample"],flush=True)


if __name__ == "__main__":
    main()
