#!/usr/bin/env python3
"""Pair ordinal face samples in same-producer schema-2 toe gap snapshots."""

from __future__ import annotations

import argparse
from bisect import bisect_right
from itertools import accumulate
import json
import math
from pathlib import Path

from toe_gap_diagnostic import (
    DOUBLE_AREA_EPSILON,
    Surface,
    halton,
    obj,
    parse_frame,
    parse_local_boxes,
    parse_normal_sector,
    selected_local,
    sha,
    source,
    stats_mm,
)
from toe_gap_suite import (
    CONTACT_MODES,
    EXPECTED_SUBREGIONS,
    SIDES,
    discover_plan,
    parse_csv,
    validate_case_config,
)

SUPPORTED = ("standard", "athletic")
REGIONS = tuple(
    f"{side}_{name}"
    for side in SIDES
    for name, (_, role) in EXPECTED_SUBREGIONS.items()
    if role in ("contact_expected", "cut_ring", "span_suspension_allowed")
)
MAX_POINTS_PER_COHORT = 200_000
MAX_SAMPLES = 4096
DELTA_TOLERANCE_MM = .001
REPORT_SCHEMA = "reachin.toe-gap-paired-diagnostic.v1"
ORDINAL_SCOPE = (
    "Same ordered face indices and corner weights on retained snapshot topology. "
    "This requires a trusted, same-producer, index-preserving generation pair; "
    "matching bytes and index order do not certify material identity for arbitrary assets."
)


def decode(data):
    def unique(pairs):
        row = {}
        for key, value in pairs:
            if key in row:
                raise ValueError(f"duplicate JSON key {key!r}")
            row[key] = value
        return row

    def invalid(value):
        raise ValueError(f"nonfinite JSON constant {value!r}")

    row = json.loads(data, object_pairs_hook=unique, parse_constant=invalid)
    if not isinstance(row, dict):
        raise ValueError("expected a JSON object")
    return row


def canonical(row):
    return json.dumps(row, sort_keys=True, allow_nan=False)


def match_except_mode(first, second, label):
    def variant(row):
        return {key: value for key, value in row.items() if key != "contact_mode"}

    if canonical(variant(first)) != canonical(variant(second)):
        raise ValueError(f"{label}: source inputs differ outside contact_mode")


def load_receipt(path):
    data = source(path)
    report = decode(data)
    cfg = report.get("config")
    cases = report.get("cases")
    if (
        report.get("schema") != "reachin.toe-gap-suite.v1"
        or not isinstance(cfg, dict)
        or cfg.get("layout") != "body_pose_nested"
        or type(cfg.get("samples")) is not int
        or not 32 <= cfg["samples"] <= MAX_SAMPLES
        or type(cfg.get("near_mm")) not in (float, int)
        or not .01 <= cfg["near_mm"] <= 30
        or not isinstance(cases, list)
        or not 1 <= len(cases) <= 45
    ):
        raise ValueError(f"{path.name}: expected a nested #118 suite receipt")
    indexed = {}
    for case in cases:
        if not isinstance(case, dict):
            raise ValueError(f"{path.name}: malformed suite case")
        key = tuple(case.get(field) for field in ("body", "pose", "lod"))
        if type(key[0]) is not str or type(key[1]) is not str or type(key[2]) is not int:
            raise ValueError(f"{path.name}: invalid suite case key")
        if key in indexed:
            raise ValueError(f"{path.name}: duplicate suite case key")
        indexed[key] = case
    return indexed, cfg, sha(data)


def checked_case(receipt, key, mode, body_data, stocking_data, region_data):
    if key not in receipt:
        raise ValueError(f"{key}: absent from {mode} #118 receipt")
    case = receipt[key]
    inputs = {
        "body_obj_sha256": sha(body_data),
        "stocking_obj_sha256": sha(stocking_data),
        "region_manifest_sha256": sha(region_data),
    }
    if (
        type(case.get("schema")) is not int
        or case["schema"] != 2
        or case.get("contact_mode") != mode
        or case.get("input_lineage") != inputs
    ):
        raise ValueError(f"{key}: {mode} #118 receipt schema/mode or input SHA mismatch")
    return case, inputs


def require_same_indices(base, contact):
    if len(base.vertices) != len(contact.vertices) or base.faces != contact.faces:
        raise ValueError("stocking face index array or vertex count differs")


def witnesses(surface, ids, samples):
    areas = [surface.areas[face] for face in ids]
    if not ids or any(not math.isfinite(a) or a * 2 <= DOUBLE_AREA_EPSILON for a in areas):
        raise ValueError("empty or degenerate fixed face support")
    prefix = list(accumulate(areas))
    for i in range(samples):
        face = ids[bisect_right(prefix, prefix[-1] * ((i + .5) / samples))]
        u, v = math.sqrt(halton(i + 1, 2)), halton(i + 1, 3)
        yield face, (1 - u, u * (1 - v), u * v)


def interpolate(triangle, weights):
    a, b, c = triangle
    u, v, w = weights
    return tuple(a[i] * u + b[i] * v + c[i] * w for i in range(3))


def fixed_samples(body, base, contact, ids, samples):
    if any(contact.areas[face] * 2 <= DOUBLE_AREA_EPSILON for face in ids):
        raise ValueError("fixed face becomes degenerate in contact snapshot")
    initial, fitted = [], []
    for face, weights in witnesses(base, ids, samples):
        initial.append(body.distance(interpolate(base.triangles[face], weights)))
        fitted.append(body.distance(interpolate(contact.triangles[face], weights)))
    deltas_m = [after - before for before, after in zip(initial, fitted, strict=True)]
    before, after = stats_mm(initial), stats_mm(fitted)
    closer = sum(x * 1000 < -DELTA_TOLERANCE_MM for x in deltas_m)
    farther = sum(x * 1000 > DELTA_TOLERANCE_MM for x in deltas_m)
    return {
        "samples": len(deltas_m),
        "baseline_distance_mm": before,
        "contact_distance_mm": after,
        "change_of_quantile_mm": {q: after[q] - before[q] for q in ("p50", "p95")},
        "paired_point_delta_mm": stats_mm(deltas_m),
        "pair_counts": {"closer": closer, "unchanged": len(deltas_m) - closer - farther, "farther": farther},
    }


def recorded_distance(case, name, candidate_count, sample_count):
    data = case["regions"][name]["stocking_to_body"]
    stats = data["unsigned_distance_mm"]
    if (
        type(data["candidate_faces"]) is not int
        or data["candidate_faces"] != candidate_count
        or type(data["sample_count"]) is not int
        or data["sample_count"] != sample_count
        or not isinstance(stats, dict)
        or any(type(stats[q]) not in (float, int) or not math.isfinite(stats[q])
               or stats[q] < 0 for q in ("p50", "p95"))
        or stats["p50"] > stats["p95"]
    ):
        raise ValueError(f"{name}: #118 receipt has inconsistent regional coverage or distances")
    return {q: stats[q] for q in ("p50", "p95")}


def compare_support(body, base, contact, before_ids, after_ids, samples):
    before_set, after_set = set(before_ids), set(after_ids)
    common = sorted(before_set & after_set)
    if not common:
        raise ValueError("empty common face support")
    base_area = sum(base.areas[i] for i in before_ids)
    common_area = sum(base.areas[i] for i in common)
    return {
        "baseline_face_count": len(before_ids),
        "contact_face_count": len(after_ids),
        "common_face_count": len(common),
        "common_fraction_of_baseline_area": common_area / base_area,
        "added_face_indices": sorted(after_set - before_set),
        "removed_face_indices": sorted(before_set - after_set),
        "fixed_baseline": fixed_samples(body, base, contact, before_ids, samples),
        "fixed_common": fixed_samples(body, base, contact, common, samples),
    }


def region_comparison(body, base, contact, config, name, samples, cases, report_count):
    region = next(r for r in config["regions"] if r["name"] == name)
    if region.get("kind") != "local_box":
        raise ValueError(f"{name}: needs supported local_box evidence")
    frame_name = region["frame"]
    frame = parse_frame(frame_name, config["frames"][frame_name])
    boxes = parse_local_boxes(region)
    sector = parse_normal_sector(region.get("normal_sector"))
    rule = region.get("selection_rule", "centroid")
    if rule not in ("centroid", "all_vertices"):
        raise ValueError(f"{name}: invalid face selection rule")
    before, after = (selected_local(s, frame, boxes, rule, sector) for s in (base, contact))
    values = [recorded_distance(c, name, len(ids), report_count) for c, ids in zip(cases, (before, after))]
    result = compare_support(body, base, contact, before, after, samples)
    result["region"] = name
    result["independently_selected_as_reported"] = dict(zip(CONTACT_MODES, values))
    return result


def run_paired(
    baseline_dir, contact_dir, baseline_receipt, contact_receipt,
    bodies="standard,athletic", poses=None, lods=None,
    regions="right_toe_peak", samples=512,
):
    names = parse_csv(regions)
    if type(samples) is not int or not 1 <= samples <= MAX_SAMPLES:
        raise ValueError(f"samples must be between 1 and {MAX_SAMPLES}")
    if not set(names).issubset(REGIONS):
        raise ValueError("select known bilateral toe local subregions, not legacy/global bands")
    roots = [Path(p) for p in (baseline_dir, contact_dir)]
    plans = [discover_plan(p, bodies, poses, lods) for p in roots]
    manifest_bytes = [source(p / "suite-manifest.json", 64 << 10) for p in roots]
    # Re-read with duplicate/nonfinite JSON checks before using either plan.
    manifests = [decode(data) for data in manifest_bytes]
    for i, (plan, manifest) in enumerate(zip(plans, manifests)):
        if plan[3] or plan[5] is None or (
            manifest.get("schema") != 2
            or manifest.get("contact_mode") != CONTACT_MODES[i]
        ):
            raise ValueError("requires nested schema-2 baseline and toe_contact manifests")
    match_except_mode(*manifests, "suite manifests")
    if plans[0][:3] != plans[1][:3] or not set(plans[0][0]).issubset(SUPPORTED):
        raise ValueError("case plan differs or includes a Generic/unsupported body")
    B, P, L = plans[0][:3]
    if len(B) * len(P) * len(L) * len(names) * samples > MAX_POINTS_PER_COHORT:
        raise ValueError("paired point budget exceeded; select fewer cases/regions or samples")
    receipts = [load_receipt(Path(p)) for p in (baseline_receipt, contact_receipt)]
    cfg_a, cfg_b = (row[1] for row in receipts)
    if canonical({k: cfg_a.get(k) for k in ("samples", "near_mm")}) != canonical(
        {k: cfg_b.get(k) for k in ("samples", "near_mm")}
    ):
        raise ValueError("#118 receipt sampling parameters differ")

    cases = []
    for first, second in zip(plans[0][4], plans[1][4], strict=True):
        body_id, pose, case_dir_a, body_path_a, region_path_a, files_a = first
        _, _, case_dir_b, body_path_b, region_path_b, files_b = second
        body_data = [source(p) for p in (body_path_a, body_path_b)]
        recipe_data = [source(p / "recipe.rsk.json", 256 << 10) for p in (case_dir_a, case_dir_b)]
        if body_data[0] != body_data[1] or recipe_data[0] != recipe_data[1]:
            raise ValueError(f"{body_id}/{pose}: body OBJ or recipe bytes differ")
        decode(recipe_data[0])
        region_data = [source(p, 256 << 10) for p in (region_path_a, region_path_b)]
        configs = [decode(raw) for raw in region_data]
        for config, mode in zip(configs, CONTACT_MODES):
            if config.get("units") != "m":
                raise ValueError(f"{body_id}/{pose}: expected metre-space region evidence")
            validate_case_config(config, body_id, pose, 2, mode)
        match_except_mode(*configs, f"{body_id}/{pose} region manifests")
        body = Surface(obj(body_data[0]))
        for lod in L:
            key = (body_id, pose, lod)
            sock_data = [source(p) for p in (files_a[lod], files_b[lod])]
            source_rows = [
                checked_case(receipt[0], key, mode, b, s, r)
                for receipt, mode, b, s, r in zip(receipts, CONTACT_MODES, body_data, sock_data, region_data)
            ]
            base_mesh, contact_mesh = (obj(raw) for raw in sock_data)
            require_same_indices(base_mesh, contact_mesh)
            base, contact = Surface(base_mesh), Surface(contact_mesh)
            measurements = [
                region_comparison(body, base, contact, configs[0], name, samples,
                                  [row[0] for row in source_rows], cfg_a["samples"])
                for name in names
            ]
            cases.append({
                "body": body_id, "pose": pose, "lod": lod,
                "recipe_sha256": sha(recipe_data[0]),
                "input_lineage": dict(zip(CONTACT_MODES, [row[1] for row in source_rows])),
                "regions": measurements,
            })
    return {
        "schema": REPORT_SCHEMA,
        "scope": ORDINAL_SCOPE,
        "limitations": [
            "Geometry-only unsigned distance, not physical fit, pressure, penetration, or continuous safety.",
            "#118 values are original independently selected reports, not a same-point delta.",
            "No change to #118 report schema, selection, thresholds, or acceptance.",
        ],
        "point_delta_tolerance_mm": DELTA_TOLERANCE_MM,
        "samples_per_cohort": samples,
        "suite_manifest_sha256": dict(zip(CONTACT_MODES, map(sha, manifest_bytes))),
        "suite_receipt_sha256": dict(zip(CONTACT_MODES, [row[2] for row in receipts])),
        "cases": cases,
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("baseline-dir", "contact-dir", "baseline-receipt", "contact-receipt", "output"):
        p.add_argument(f"--{name}", type=Path, required=True)
    p.add_argument("--bodies", default="standard,athletic")
    p.add_argument("--poses")
    p.add_argument("--lods")
    p.add_argument("--regions", default="right_toe_peak")
    p.add_argument("--samples", default=512, type=int)
    args = p.parse_args()
    try:
        if args.output.exists() or args.output.is_symlink():
            raise ValueError("output already exists")
        report = run_paired(
            args.baseline_dir, args.contact_dir, args.baseline_receipt, args.contact_receipt,
            args.bodies, args.poses, args.lods, args.regions, args.samples,
        )
        raw = json.dumps(report, sort_keys=True, indent=2, allow_nan=False)
        with args.output.open("x", encoding="utf-8") as stream:
            stream.write(raw + "\n")
    except (KeyError, TypeError, ValueError, OSError, ArithmeticError) as error:
        p.exit(2, f"toe gap paired diagnostic: {error}\n")


if __name__ == "__main__":
    main()
