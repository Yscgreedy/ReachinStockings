#!/usr/bin/env python3
"""Multi-body x multi-LOD x multi-pose toe-gap benchmark suite runner (#118B).

Evaluates a directory tree produced by `toe_gap_inputs`, emits structured JSON
and optional Markdown summary tables, checks explicitly documented uncalibrated
engineering thresholds (physical calibration tracked in #19), and fails closed
on missing inputs or unexpected negative signed penetration.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys

from toe_gap_diagnostic import (
    BRIDGE_STATIONS,
    Surface,
    analyze_surfaces,
    obj,
    sha,
    source,
    write_contour_svgs,
)

DEFAULT_BODIES = ("standard", "generic", "athletic")
DEFAULT_LODS = (0, 1, 2)
KNOWN_POSES = ("neutral", "a_pose", "seated", "seated_crossed", "high_heel")
CONTACT_MODES = ("baseline", "toe_contact")
EXPECTED_SUBREGIONS = {
    "forefoot": ("forefoot_legacy", "legacy_band"),
    "cut_ring": ("cut_ring", "cut_ring"),
    "toe_peak": ("toe_peak", "contact_expected"),
    "toe_dorsal": ("toe_dorsal", "contact_expected"),
    "toe_plantar": ("toe_plantar", "contact_expected"),
    "toe_medial_margin": ("toe_medial_margin", "contact_expected"),
    "toe_lateral_margin": ("toe_lateral_margin", "contact_expected"),
    "inter_toe_span": ("inter_toe_span", "span_suspension_allowed"),
}
SIDES = ("left", "right")

ENGINEERING_PROXY_THRESHOLDS = {
    "calibration_status": "uncalibrated_engineering_proxy",
    "calibration_issue_ref": "#19",
    "disclaimer": (
        "All numerical limits are uncalibrated geometric engineering proxies for "
        "regression screening only — not measured textile fit, skin pressure, "
        "comfort, or physical calibration (tracked in #19)."
    ),
    "hard_gates": {
        "max_penetration_inside_samples": 0,
        "min_signed_known_distance_mm": -0.10,
        "max_contact_expected_p50_envelope_mm": 18.0,
        "min_span_bridge_vs_chord_up_mm": -4.0,
        "min_closed_body_classified_fraction": 0.95,
        "require_nonempty_supported_subregions": True,
        "expected_bilateral_supported_bodies": ["standard", "athletic"],
    },
    "aspirational_contact_proxies": {
        "contact_expected_p50_target_mm": 3.0,
        "contact_expected_p95_target_mm": 6.0,
        "contact_expected_near_2mm_target": 0.50,
        "cut_ring_p50_target_mm": 4.0,
        "span_suspension_allowed_note": (
            "inter_toe_span allows suspended knit bridging over recessed inter-toe "
            "clefts; it is checked for penetration and bridge collapse rather than "
            "contact_expected proximity targets."
        ),
    },
}


def parse_csv(raw, transform=str):
    items = [transform(tok.strip()) for tok in raw.split(",") if tok.strip()]
    if not items or len(set(items)) != len(items):
        raise ValueError(f"invalid or duplicate CSV list: '{raw}'")
    return tuple(items)


def plan_values(value, allowed, label):
    if not isinstance(value, (list, tuple)) or not value:
        raise ValueError(f"{label} must be a nonempty list")
    if any(type(item) is not type(allowed[0]) or item not in allowed for item in value):
        raise ValueError(f"{label} contains an unsupported value")
    if len(set(value)) != len(value):
        raise ValueError(f"{label} contains duplicate values")
    return tuple(value)


def parse_plan_manifest(input_dir):
    path = input_dir / "suite-manifest.json"
    if not path.exists() and not path.is_symlink():
        return None
    manifest = json.loads(source(path, 64 << 10))
    if (
        not isinstance(manifest, dict)
        or type(manifest.get("schema")) is not int
        or manifest["schema"] not in (1, 2)
        or manifest.get("layout") != "body_pose_nested"
        or manifest.get("contact_mode") not in CONTACT_MODES
    ):
        raise ValueError("invalid nested suite manifest schema, layout, or contact_mode")
    for key, allowed in (("bodies", DEFAULT_BODIES), ("poses", KNOWN_POSES), ("lods", DEFAULT_LODS)):
        manifest[key] = plan_values(manifest.get(key), allowed, f"suite manifest {key}")
    return manifest


def discover_plan(input_dir, bodies_arg, poses_arg, lods_arg):
    if not input_dir.is_dir():
        raise ValueError(f"input directory does not exist: {input_dir}")
    manifest = parse_plan_manifest(input_dir)
    bodies = plan_values(
        parse_csv(bodies_arg) if bodies_arg is not None
        else manifest["bodies"] if manifest else DEFAULT_BODIES,
        DEFAULT_BODIES, "bodies",
    )
    lods = plan_values(
        parse_csv(lods_arg, int) if lods_arg is not None
        else manifest["lods"] if manifest else DEFAULT_LODS,
        DEFAULT_LODS, "lods",
    )
    first_body_dir = input_dir / bodies[0]
    flat_layout = manifest is None and (first_body_dir / "body.obj").is_file()
    if poses_arg is not None:
        poses = (
            (manifest["poses"] if manifest else KNOWN_POSES)
            if poses_arg == "all" else parse_csv(poses_arg)
        )
    elif manifest:
        poses = manifest["poses"]
    elif flat_layout:
        poses = ("neutral",)
    else:
        poses = tuple(p for p in KNOWN_POSES if (first_body_dir / p).is_dir())
    poses = plan_values(poses, KNOWN_POSES, "poses")
    if flat_layout and poses != ("neutral",):
        raise ValueError("the flat snapshot layout only supports neutral pose")
    if manifest:
        for key, values in (("bodies", bodies), ("poses", poses), ("lods", lods)):
            if not set(values).issubset(manifest[key]):
                raise ValueError(f"requested {key} are outside the suite manifest")

    missing = []
    entries = []
    for body_id in bodies:
        for pose_id in poses:
            case_dir = input_dir / body_id if flat_layout else input_dir / body_id / pose_id
            body_obj = case_dir / "body.obj"
            regions_json = case_dir / "regions.json"
            for req in (body_obj, regions_json):
                if not req.is_file():
                    missing.append(str(req))
            lod_files = {}
            for lod in lods:
                sock_obj = case_dir / f"stocking-lod{lod}.obj"
                if not sock_obj.is_file():
                    missing.append(str(sock_obj))
                lod_files[lod] = sock_obj
            entries.append((body_id, pose_id, case_dir, body_obj, regions_json, lod_files))

    if missing:
        preview = ", ".join(missing[:6])
        more = f" (+{len(missing) - 6} more)" if len(missing) > 6 else ""
        raise ValueError(f"missing required snapshot inputs ({len(missing)}): {preview}{more}")
    return bodies, poses, lods, flat_layout, entries, manifest


def validate_case_config(config, body_id, pose_id, expected_schema, expected_mode):
    prefix = f"{body_id}/{pose_id}"
    if not isinstance(config, dict) or type(config.get("schema")) is not int:
        raise ValueError(f"{prefix}: expected a versioned regions object")
    schema = config["schema"]
    if schema not in (1, 2) or (expected_schema is not None and schema != expected_schema):
        raise ValueError(f"{prefix}: region schema does not match the suite")
    pose_label = "neutral_unskinned" if pose_id == "neutral" else pose_id
    if config.get("fixture") != body_id or config.get("pose") != pose_label:
        raise ValueError(f"{prefix}: fixture or pose does not match the suite case")

    mode = config.get("contact_mode") if schema == 2 else expected_mode
    if schema == 2 and (
        config.get("pose_preset") != pose_id
        or mode not in CONTACT_MODES
        or (expected_mode is not None and mode != expected_mode)
    ):
        raise ValueError(f"{prefix}: pose preset or contact_mode does not match the suite case")

    regions = config.get("regions")
    if not isinstance(regions, list) or any(not isinstance(r, dict) for r in regions):
        raise ValueError(f"{prefix}: expected a region list")
    names = [r.get("name") for r in regions]
    suffixes = ("forefoot",) if schema == 1 else tuple(EXPECTED_SUBREGIONS)
    expected = {f"{side}_{suffix}" for side in SIDES for suffix in suffixes}
    if any(not isinstance(n, str) for n in names) or len(names) != len(expected) or set(names) != expected:
        raise ValueError(f"{prefix}: expected all bilateral schema-{schema} regions exactly once")

    if schema == 2:
        frames = config.get("frames")
        if not isinstance(frames, dict) or set(frames) != set(SIDES):
            raise ValueError(f"{prefix}: expected exactly two named side frames")
        for side in SIDES:
            frame = frames[side]
            if not isinstance(frame, dict) or frame.get("side") != side:
                raise ValueError(f"{prefix}: mismatched {side} frame")
            fallback = "UnsupportedDistalTransition" if body_id == "generic" else None
            if "unsupported_fallback" not in frame or frame["unsupported_fallback"] != fallback:
                raise ValueError(f"{prefix}: unexpected {side} frame fallback, expected {fallback}")
            confidence = frame.get("confidence")
            # Bounded comparisons reject NaN/inf without converting arbitrary
            # JSON integers to float; bool is explicitly not an evidence score.
            if type(confidence) not in (int, float) or (
                confidence != 0 if body_id == "generic" else not 0 < confidence <= 1
            ):
                raise ValueError(f"{prefix}: invalid {side} frame confidence")
        for row in regions:
            side, suffix = row["name"].split("_", 1)
            subregion, role = EXPECTED_SUBREGIONS[suffix]
            expected_kinds = ("world_aabb", "local_box") if suffix == "forefoot" else ("local_box", "unsupported")
            kind = row.get("kind")
            actual_frame = row.get("frame")
            expected_frame = None if kind == "world_aabb" else side
            if (
                row.get("side") != side
                or row.get("subregion") != subregion
                or row.get("subregion_role") != role
                or row.get("span_suspension_allowed") is not (suffix == "inter_toe_span")
                or kind not in expected_kinds
                or (kind == "unsupported") != (row.get("unsupported_reason") is not None)
                or actual_frame != expected_frame
            ):
                raise ValueError(f"{prefix}/{row['name']}: mismatched region kind, role, side, or frame")
    return schema, mode


def evaluate_region_gates(body_id, pose_id, lod, rname, rdata, samples, thresholds):
    hard = thresholds["hard_gates"]
    prox = thresholds["aspirational_contact_proxies"]
    failures = []
    proxy_notes = []

    role = rdata.get("subregion_role", "legacy_band")
    unsupported = rdata.get("unsupported_reason")
    prefix = f"{body_id}/{pose_id}/lod{lod}/{rname}"

    if unsupported is not None:
        if (
            body_id in hard["expected_bilateral_supported_bodies"]
            or role == "legacy_band"
            or unsupported != "UnsupportedDistalTransition"
        ):
            failures.append(f"{prefix}: unexpected unsupported_reason '{unsupported}'")
        return failures, proxy_notes, "unsupported_fallback"

    fwd = rdata["stocking_to_body"]
    # The recessed span can contain no body surface at all. The forward
    # signed samples and every stocking bridge station are still mandatory.
    lanes = (fwd,) if role == "span_suspension_allowed" else (fwd, rdata["body_to_stocking"])
    if hard["require_nonempty_supported_subregions"] and any(
        row["candidate_faces"] == 0 or row["sample_count"] != samples
        or row["unsigned_distance_mm"] is None for row in lanes
    ):
        failures.append(f"{prefix}: incomplete body or stocking sample evidence in supported region")
    if body_id == "generic" and role != "legacy_band":
        failures.append(f"{prefix}: expected explicit Generic UnsupportedDistalTransition fallback")

    inside_count = fwd["sign_class_counts"].get("inside", 0)
    if inside_count > hard["max_penetration_inside_samples"]:
        failures.append(
            f"{prefix}: negative signed penetration ({inside_count} inside samples)"
        )
    signed_stats = fwd["signed_known_distance_mm"]
    if signed_stats is not None and signed_stats["min"] < hard["min_signed_known_distance_mm"]:
        failures.append(
            f"{prefix}: min signed distance {signed_stats['min']:.3f} mm < "
            f"{hard['min_signed_known_distance_mm']:.2f} mm"
        )
    classified = fwd["classified_fraction"]
    if signed_stats is None or classified is None or classified < hard["min_closed_body_classified_fraction"]:
        failures.append(f"{prefix}: insufficient forward signed evidence (classified fraction {classified})")

    u_stats = fwd["unsigned_distance_mm"]
    if role == "contact_expected" and u_stats is not None:
        if u_stats["p50"] > hard["max_contact_expected_p50_envelope_mm"]:
            failures.append(
                f"{prefix}: gross envelope inflation p50={u_stats['p50']:.2f} mm > "
                f"{hard['max_contact_expected_p50_envelope_mm']:.1f} mm"
            )
        if u_stats["p50"] > prox["contact_expected_p50_target_mm"]:
            proxy_notes.append(
                f"{prefix}: p50={u_stats['p50']:.2f}mm > proxy {prox['contact_expected_p50_target_mm']:.1f}mm"
            )
        if u_stats["p95"] > prox["contact_expected_p95_target_mm"]:
            proxy_notes.append(
                f"{prefix}: p95={u_stats['p95']:.2f}mm > proxy {prox['contact_expected_p95_target_mm']:.1f}mm"
            )
    elif role == "cut_ring" and u_stats is not None:
        if u_stats["p50"] > prox["cut_ring_p50_target_mm"]:
            proxy_notes.append(
                f"{prefix}: p50={u_stats['p50']:.2f}mm > proxy {prox['cut_ring_p50_target_mm']:.1f}mm"
            )
    elif role == "span_suspension_allowed":
        bridge = rdata.get("span_bridge_metrics")
        if not bridge or not bridge["chord_count"] or any(
            chord["stocking_stations_sampled"] != len(BRIDGE_STATIONS)
            for chord in bridge["chords"]
        ):
            failures.append(f"{prefix}: missing or incomplete inter-toe bridge station evidence")
        if bridge and bridge.get("min_stocking_vs_chord_up_mm") is not None:
            min_chord = bridge["min_stocking_vs_chord_up_mm"]
            if min_chord < hard["min_span_bridge_vs_chord_up_mm"]:
                failures.append(
                    f"{prefix}: inter-toe bridge collapse {min_chord:.2f} mm < "
                    f"{hard['min_span_bridge_vs_chord_up_mm']:.1f} mm"
                )

    if failures:
        return failures, proxy_notes, "hard_fail"
    if proxy_notes:
        return failures, proxy_notes, "above_proxy_baseline_gap"
    return failures, proxy_notes, "within_proxy"


def load_baseline_index(path):
    if path is None:
        return {}
    raw = json.loads(source(path, 32 << 20))
    idx = {}
    for case in raw.get("cases", []):
        key = (case["body"], case["pose"], int(case["lod"]))
        idx[key] = case.get("regions", {})
    return idx


def run_suite(
    input_dir,
    bodies_arg=None,
    poses_arg=None,
    lods_arg=None,
    samples=512,
    near_mm=2.0,
    svg_dir=None,
    svg_lods=(0,),
    baseline_json=None,
    fail_on_proxy_targets=False,
    thresholds=None,
):
    thresholds = thresholds or ENGINEERING_PROXY_THRESHOLDS
    bodies, poses, lods, flat_layout, entries, manifest = discover_plan(
        Path(input_dir), bodies_arg, poses_arg, lods_arg
    )
    expected_schema = manifest["schema"] if manifest else None
    expected_mode = manifest["contact_mode"] if manifest else None
    svg_lods = plan_values(svg_lods, DEFAULT_LODS, "SVG LODs")
    baseline_idx = load_baseline_index(Path(baseline_json)) if baseline_json else {}
    svg_root = Path(svg_dir) if svg_dir is not None else None
    if svg_root is not None:
        svg_root.mkdir(exist_ok=False)

    cases = []
    all_hard_failures = []
    all_proxy_notes = []
    total_penetration = 0
    unsupported_fallback_cases = 0

    for body_id, pose_id, _case_dir, body_obj, regions_json, lod_files in entries:
        body_bytes = source(body_obj)
        region_bytes = source(regions_json, 256 << 10)
        config = json.loads(region_bytes)
        expected_schema, expected_mode = validate_case_config(
            config, body_id, pose_id, expected_schema, expected_mode
        )
        body_surf = Surface(obj(body_bytes))
        body_sha = sha(body_bytes)
        region_sha = sha(region_bytes)
        body_parity = bool(body_surf.audit["parity_eligible_topology"])

        for lod in lods:
            sock_bytes = source(lod_files[lod])
            sock_surf = Surface(obj(sock_bytes))
            report = analyze_surfaces(body_surf, sock_surf, config, samples, near_mm)
            report["input_lineage"] = {
                "body_obj_sha256": body_sha,
                "stocking_obj_sha256": sha(sock_bytes),
                "region_manifest_sha256": region_sha,
            }

            svg_files = []
            if svg_root is not None and lod in svg_lods:
                case_svg_dir = svg_root / body_id / pose_id / f"lod{lod}"
                case_svg_dir.parent.mkdir(parents=True, exist_ok=True)
                written = write_contour_svgs(body_surf, sock_surf, config, report, case_svg_dir)
                svg_files = [f"{body_id}/{pose_id}/lod{lod}/{name}" for name in written]

            case_failures = []
            if not body_parity:
                case_failures.append(
                    f"{body_id}/{pose_id}/lod{lod}: body topology is not eligible for signed parity"
                )
            case_proxy = []
            region_verdicts = {}
            base_regions = baseline_idx.get((body_id, pose_id, lod), {})

            has_fallback = False
            for rname, rdata in report["regions"].items():
                r_fail, r_prox, status = evaluate_region_gates(
                    body_id, pose_id, lod, rname, rdata, samples, thresholds
                )
                if status == "unsupported_fallback":
                    has_fallback = True
                case_failures.extend(r_fail)
                case_proxy.extend(r_prox)
                total_penetration += rdata["stocking_to_body"]["sign_class_counts"].get("inside", 0)
                verdict = {"status": status}
                if rname in base_regions:
                    b_u = base_regions[rname]["stocking_to_body"].get("unsigned_distance_mm")
                    c_u = rdata["stocking_to_body"].get("unsigned_distance_mm")
                    if b_u is not None and c_u is not None:
                        verdict["delta_vs_baseline_p50_mm"] = c_u["p50"] - b_u["p50"]
                        verdict["delta_vs_baseline_p95_mm"] = c_u["p95"] - b_u["p95"]
                region_verdicts[rname] = verdict

            if has_fallback:
                unsupported_fallback_cases += 1
            all_hard_failures.extend(case_failures)
            all_proxy_notes.extend(case_proxy)
            cases.append({
                "body": body_id,
                "pose": pose_id,
                "lod": lod,
                "schema": report["schema"],
                "contact_mode": report.get("contact_mode"),
                "input_lineage": report["input_lineage"],
                "topology": report["topology"],
                "frames": report.get("frames", {}),
                "regions": report["regions"],
                "region_verdicts": region_verdicts,
                "dorsal_probes": report["dorsal_probes"],
                "svg_outputs": svg_files,
                "hard_gate_passed": not case_failures,
                "hard_failures": case_failures,
                "proxy_notes": case_proxy,
            })

    hard_passed = sum(1 for c in cases if c["hard_gate_passed"])
    if len(cases) != len(bodies) * len(poses) * len(lods) or not cases:
        raise ValueError("suite produced no cases or an incomplete selection")
    gate_ok = not all_hard_failures and (not fail_on_proxy_targets or not all_proxy_notes)
    return {
        "schema": "reachin.toe-gap-suite.v1",
        "thresholds": thresholds,
        "config": {
            "layout": "flat_neutral" if flat_layout else "body_pose_nested",
            "bodies": list(bodies),
            "poses": list(poses),
            "lods": list(lods),
            "samples": samples,
            "near_mm": near_mm,
            "fail_on_proxy_targets": fail_on_proxy_targets,
            "has_baseline_comparison": bool(baseline_idx),
            "baseline_comparison_semantics": (
                "unverified keyed deltas for diagnostics only; not used by gates"
                if baseline_idx else None
            ),
        },
        "summary": {
            "total_cases": len(cases),
            "passed_hard_gates": hard_passed,
            "failed_hard_gates": len(cases) - hard_passed,
            "total_penetration_inside_samples": total_penetration,
            "unsupported_fallback_cases": unsupported_fallback_cases,
            "hard_failure_count": len(all_hard_failures),
            "proxy_note_count": len(all_proxy_notes),
            "gate_passed": gate_ok,
            "hard_failures": all_hard_failures,
        },
        "cases": cases,
    }


def _fmt_num(val, digits=2):
    return "n/a" if val is None else f"{val:.{digits}f}"


def format_markdown(suite_report):
    s = suite_report["summary"]
    cfg = suite_report["config"]
    thr = suite_report["thresholds"]
    lines = [
        "# Toe Gap Multi-Pose / Multi-LOD Benchmark Summary (#118B)",
        "",
        f"> **Calibration status:** `{thr['calibration_status']}` ({thr['calibration_issue_ref']}). "
        f"{thr['disclaimer']}",
        "",
        f"- **Bodies:** {', '.join(cfg['bodies'])}",
        f"- **Poses:** {', '.join(cfg['poses'])}",
        f"- **LODs:** {', '.join(str(x) for x in cfg['lods'])}",
        f"- **Samples / near threshold:** `{cfg['samples']}` samples, `{cfg['near_mm']} mm`",
        f"- **Hard gates:** `{s['passed_hard_gates']}/{s['total_cases']}` passed | "
        f"Total penetration `inside` samples: `{s['total_penetration_inside_samples']}` | "
        f"Fallback cases (e.g. Generic): `{s['unsupported_fallback_cases']}`",
        "",
        "## Legacy Forefoot Band Overview (Stocking-to-Body, mm)",
        "",
        "| Body | Pose | LOD | L p50 / p95 | L near@2mm | L inside | R p50 / p95 | R near@2mm | R inside | Gate |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---|",
    ]
    for c in suite_report["cases"]:
        lf = c["regions"].get("left_forefoot")
        rf = c["regions"].get("right_forefoot")

        def cell(reg):
            if not reg or reg["stocking_to_body"]["unsigned_distance_mm"] is None:
                return "n/a", "n/a", "n/a"
            u = reg["stocking_to_body"]["unsigned_distance_mm"]
            nf = reg["stocking_to_body"]["sample_near_fraction_unsigned"]
            ins = reg["stocking_to_body"]["sign_class_counts"].get("inside", 0)
            return f"{u['p50']:.2f} / {u['p95']:.2f}", f"{nf * 100:.1f}%", str(ins)

        l_gap, l_near, l_ins = cell(lf)
        r_gap, r_near, r_ins = cell(rf)
        gate = "PASS" if c["hard_gate_passed"] else "FAIL"
        lines.append(
            f"| {c['body']} | {c['pose']} | {c['lod']} | {l_gap} | {l_near} | {l_ins} "
            f"| {r_gap} | {r_near} | {r_ins} | {gate} |"
        )

    schema2_lod0 = [c for c in suite_report["cases"] if c["schema"] == 2 and c["lod"] == 0]
    if schema2_lod0:
        lines.extend([
            "",
            "## Foot-Local Subregion Breakdown (LOD0, Stocking-to-Body, mm)",
            "",
            "| Body | Pose | Region | Role | p50 / p95 | Near@2mm | Inside | Bridge vs Chord | Status |",
            "|---|---|---|---|---:|---:|---:|---:|---|",
        ])
        for c in schema2_lod0:
            for rname, rdata in c["regions"].items():
                if rdata.get("subregion_role") == "legacy_band":
                    continue
                role = rdata.get("subregion_role", "n/a")
                un = rdata.get("unsupported_reason")
                verdict = c["region_verdicts"][rname]["status"]
                if un is not None:
                    lines.append(
                        f"| {c['body']} | {c['pose']} | {rname} | {role} | n/a | n/a | 0 | n/a | fallback:{un} |"
                    )
                    continue
                u = rdata["stocking_to_body"]["unsigned_distance_mm"]
                nf = rdata["stocking_to_body"]["sample_near_fraction_unsigned"]
                ins = rdata["stocking_to_body"]["sign_class_counts"].get("inside", 0)
                gap_txt = "n/a" if u is None else f"{u['p50']:.2f} / {u['p95']:.2f}"
                near_txt = "n/a" if nf is None else f"{nf * 100:.1f}%"
                br = rdata.get("span_bridge_metrics")
                br_txt = (
                    _fmt_num(br.get("min_stocking_vs_chord_up_mm"))
                    if br
                    else "—"
                )
                lines.append(
                    f"| {c['body']} | {c['pose']} | {rname} | {role} | {gap_txt} | {near_txt} "
                    f"| {ins} | {br_txt} | {verdict} |"
                )

    if s["hard_failures"]:
        lines.extend(["", "## Hard Gate Failures", ""])
        for msg in s["hard_failures"]:
            lines.append(f"- {msg}")
    lines.append("")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input-dir", type=Path, required=True)
    parser.add_argument("--output-json", type=Path, required=True)
    parser.add_argument("--output-md", type=Path, default=None)
    parser.add_argument("--svg-dir", type=Path, default=None)
    parser.add_argument("--svg-lods", default="0")
    parser.add_argument("--bodies", default=None)
    parser.add_argument("--poses", default=None)
    parser.add_argument("--lods", default=None)
    parser.add_argument("--samples", type=int, default=512)
    parser.add_argument("--near-mm", type=float, default=2.0)
    parser.add_argument("--baseline-json", type=Path, default=None)
    parser.add_argument("--fail-on-proxy-targets", action="store_true")
    args = parser.parse_args()
    try:
        svg_lods = parse_csv(args.svg_lods, int)
        report = run_suite(
            input_dir=args.input_dir,
            bodies_arg=args.bodies,
            poses_arg=args.poses,
            lods_arg=args.lods,
            samples=args.samples,
            near_mm=args.near_mm,
            svg_dir=args.svg_dir,
            svg_lods=svg_lods,
            baseline_json=args.baseline_json,
            fail_on_proxy_targets=args.fail_on_proxy_targets,
        )
        with args.output_json.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True, allow_nan=False)
            stream.write("\n")
        if args.output_md is not None:
            with args.output_md.open("x", encoding="utf-8") as stream:
                stream.write(format_markdown(report))
    except (KeyError, TypeError, ValueError, OSError, OverflowError) as error:
        parser.exit(2, f"toe gap suite: {error}\n")

    if not report["summary"]["gate_passed"]:
        sys.stderr.write(
            f"toe gap suite: FAILED hard gates ({report['summary']['hard_failure_count']} failures, "
            f"{report['summary']['total_penetration_inside_samples']} penetration samples)\n"
        )
        sys.exit(1)


if __name__ == "__main__":
    main()
