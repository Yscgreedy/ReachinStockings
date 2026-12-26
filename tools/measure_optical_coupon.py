#!/usr/bin/env python3
"""Summarize the common synthetic coupon observations, without renderer dependencies."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import statistics
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCENE = ROOT / "validation/optical-coupon-v1/scene.json"
SCHEMA = "reachin.optical-coupon-observations.v1"
HOSTS = ("blender_cycles", "studio", "unreal")
CAPTURES = ("bare_black", "bare_white", "black", "white", "gray")
LUMA = (0.2126, 0.7152, 0.0722)


def luma(rgb):
    return sum(c * w for c, w in zip(rgb, LUMA))


def finite_rgb(value, context):
    if not isinstance(value, list) or len(value) != 3 or any(
        type(c) not in (int, float) or not math.isfinite(c) or c < -1e-6 for c in value
    ):
        raise ValueError(f"{context}: expected finite nonnegative scene-linear RGB")
    return value


def load_fixture(path=SCENE):
    payload = path.read_bytes()
    scene = json.loads(payload)
    if scene.get("schema") != "reachin.optical-coupon-scene.v1":
        raise ValueError("unknown scene schema")
    cases = {}
    for series in scene["series"]:
        for angle in series["angles_deg"]:
            key = (series["id"], angle)
            if key in cases:
                raise ValueError(f"duplicate fixture case: {key}")
            cases[key] = series
    return scene, cases, hashlib.sha256(payload).hexdigest()


def measure(record, key):
    colors = {name: finite_rgb(record.get(name), f"{key}/{name}") for name in CAPTURES}
    bare_b, bare_w, sample_b, sample_w, gray = (colors[name] for name in CAPTURES)
    bare_delta = [w - b for b, w in zip(bare_b, bare_w)]
    if min(bare_delta) <= 1e-4 or luma(gray) <= 1e-6:
        raise ValueError(f"{key}: insufficient bare background contrast or gray-card signal")
    glossy = record.get("glossy_direct_black")
    if glossy is not None:
        glossy = finite_rgb(glossy, f"{key}/glossy_direct_black")
    return {
        "underlying_gain_rgb": [(w-b)/d for b,w,d in zip(sample_b, sample_w, bare_delta)],
        "black_response_rgb": sample_b,
        "gray_luma": luma(gray),
        "black_response_over_gray": luma(sample_b)/luma(gray),
        "direct_glossy_over_gray": None if glossy is None else luma(glossy)/luma(gray),
    }


def synthetic_planar_gain(scene, view_angle_deg, layer_count):
    """Independent Optics V1 equation for the declared uniform front view only."""
    c,g,b = (x/255 for x in scene["synthetic_material"]["optics_rgb8"])
    if not 0 <= g <= c <= 1 or not 0 <= b <= 1-c:
        raise ValueError("synthetic fixture has an invalid Optics partition")
    beta = scene["synthetic_material"]["openpbr"]["stocking_ext"]["fresnel_beta"]
    cosine = max(0.09, abs(math.cos(math.radians(view_angle_deg))))
    opacity = b + c * (1-(g/c)**(cosine**(-beta))) if c > 0 else b
    return (1-opacity)**layer_count


def peak_width(angles, values):
    if not angles or len(angles) != len(values):
        raise ValueError("angles and values must be aligned and nonempty")
    peak_i = max(range(len(values)), key=values.__getitem__)
    peak = values[peak_i]
    report = {"peak_angle_deg": angles[peak_i], "peak": peak, "fwhm_deg": None}
    if peak <= 0:
        return {**report, "width_status": "no_positive_signal"}
    half = peak / 2
    l = next((i for i in range(peak_i - 1, -1, -1) if values[i] < half), None)
    r = next((i for i in range(peak_i + 1, len(values)) if values[i] < half), None)
    if l is None or r is None:
        return {**report, "width_status": "not_bracketed"}
    def cross(i, j):
        return angles[i] + (angles[j] - angles[i]) * (half - values[i]) / (values[j] - values[i])
    return {**report, "fwhm_deg": cross(r-1,r) - cross(l,l+1), "width_status":"sampled_linear_interpolation"}


def summarize(records, scene_path=SCENE):
    scene, wanted, digest = load_fixture(scene_path)
    hosts = defaultdict(dict)
    for packet in records:
        host = packet.get("host")
        seed = packet.get("seed")
        if packet.get("schema") != SCHEMA or packet.get("scene_sha256") != digest:
            raise ValueError("observation schema or scene digest mismatch")
        if packet.get("color_encoding") != "scene_linear_rec709" or packet.get("display_transform_applied") is not False:
            raise ValueError("need scene-linear Rec.709 observations, not tone-mapped pixels")
        if host not in HOSTS or type(seed) is not int or seed < 0 or seed in hosts[host]:
            raise ValueError("invalid host, invalid seed or duplicate repeat")
        provenance = packet.get("provenance")
        if not isinstance(provenance, dict) or not all(
            isinstance(provenance.get(k), str) and provenance[k]
            for k in ("renderer", "version", "source_commit", "source_tree", "device", "exposure")
        ):
            raise ValueError("missing renderer/commit/device/exposure provenance")
        measured = {}
        for row in packet["cases"]:
            key = row.get("series"), row.get("angle_deg")
            if not isinstance(key[0], str) or type(key[1]) not in (int,float) or key not in wanted or key in measured:
                raise ValueError(f"{host}/{seed}: unexpected/duplicate case {key}")
            measured[key] = measure(row, key)
        missing = wanted.keys() - measured.keys()
        if missing:
            raise ValueError(f"{host}/{seed}: missing cases {sorted(missing)}")
        hosts[host][seed] = (provenance, measured)

    result = {"schema": "reachin.optical-coupon-summary.v1", "scene_sha256": digest, "hosts": {}}
    for host in HOSTS:
        repeats = hosts.get(host)
        if not repeats:
            result["hosts"][host] = {"status": "unverified"}
            continue
        provenance = next(iter(repeats.values()))[0]
        if len({json.dumps(p, sort_keys=True) for p, _ in repeats.values()}) != 1:
            raise ValueError(f"{host}: repeat provenance differs")
        series_data = []
        for series in scene["series"]:
            rows = []
            for angle in series["angles_deg"]:
                vals = [m[(series["id"], angle)] for p,m in repeats.values()]
                gains = list(zip(*(x["underlying_gain_rgb"] for x in vals)))
                glossy = [x["direct_glossy_over_gray"] for x in vals]
                if any(x is None for x in glossy) and not all(x is None for x in glossy):
                    raise ValueError(f"{host}: inconsistent glossy pass availability")
                black_rgb = list(zip(*(x["black_response_rgb"] for x in vals)))
                mean_gain = [statistics.mean(v) for v in gains]
                row = {
                    "angle_deg": angle,
                    "underlying_gain_rgb": mean_gain,
                    "underlying_gain_repeat_range": None if len(vals) < 2 else [max(v)-min(v) for v in gains],
                    "black_response_rgb": [statistics.mean(v) for v in black_rgb],
                    "gray_luma": statistics.mean(x["gray_luma"] for x in vals),
                    "black_response_over_gray": statistics.mean(x["black_response_over_gray"] for x in vals),
                    "direct_glossy_over_gray": None if glossy[0] is None else statistics.mean(glossy),
                    "glossy_repeat_range": None if len(vals) < 2 or glossy[0] is None else max(glossy)-min(glossy),
                }
                if provenance.get("source_kind") == "synthetic_constants_production_nodes" and series["shape"] == "plane":
                    view = angle if series["sweep"] == "view" else series["fixed_angle_deg"]
                    expected = synthetic_planar_gain(scene, view, series["layers"])
                    tolerance = scene["reference_tolerances"]["synthetic_planar_underlying_gain_abs"]
                    error = max(abs(v-expected) for v in mean_gain)
                    row["synthetic_cpu_reference"] = {
                        "independent_layers_gain": expected, "max_channel_abs_error": error,
                        "abs_tolerance": tolerance,
                        "status": "within_tolerance" if error <= tolerance else "mismatch_requires_triage",
                    }
                rows.append(row)
            pass_availability = {x["direct_glossy_over_gray"] is not None for x in rows}
            if len(pass_availability) != 1:
                raise ValueError(f"{host}: inconsistent glossy pass by case in {series['id']}")
            use_glossy = pass_availability.pop()
            key = "direct_glossy_over_gray" if use_glossy else "black_response_over_gray"
            summary = {
                **series, "observations": rows, "peak_metric": key,
                "angular_profile": peak_width(series["angles_deg"], [x[key] for x in rows]),
            }
            series_data.append(summary)
        single = {x["angle_deg"]:x["underlying_gain_rgb"] for x in series_data[0]["observations"]}
        double = next(s for s in series_data if s["id"] == "plane_stack")
        residual = [{"angle_deg":row["angle_deg"], "gain_minus_single_squared_rgb": [
            v - t*t for v,t in zip(row["underlying_gain_rgb"], single[row["angle_deg"]])
        ]} for row in double["observations"]]
        result["hosts"][host] = {
            "status":"observed_not_parity_certified", "seeds": sorted(repeats),
            "provenance": provenance,
            "series": series_data, "double_independent_layer_residual": residual,
        }
    return result


def require_native_blender(report):
    lane = report.get("hosts", {}).get("blender_cycles", {})
    p = lane.get("provenance", {})
    receipt = p.get("native_generation_receipt")
    if p.get("source_kind") != "native_plugin_bundled_recipe" or not isinstance(receipt, dict):
        raise ValueError("native Blender coupon observation not performed")
    sha = p.get("native_binary_sha256")
    if not isinstance(sha, str) or len(sha) != 64 or receipt.get("actual_library_sha256") != sha:
        raise ValueError("native ABI library digest mismatch")
    if min(receipt.get("vertex_count",0), receipt.get("polygon_count",0)) <= 0:
        raise ValueError("native generated mesh missing")
    if p.get("capabilities", {}).get("optics_mode") != "optics_v1":
        raise ValueError("native Optics V1 was not exercised")
    if not isinstance(receipt.get("effective_recipe_sha256"), str):
        raise ValueError("native effective recipe receipt missing")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("observations", nargs="+", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--require-native-blender", action="store_true",
                        help="Fail unless the complete native Blender coupon receipt is present")
    args = parser.parse_args()
    try:
        report = summarize([json.loads(p.read_text(encoding="utf-8")) for p in args.observations])
        if args.require_native_blender:
            require_native_blender(report)
        # Exclusive create: an experiment never overwrites the previous report.
        with args.out.open("x", encoding="utf-8") as f:
            json.dump(report, f, ensure_ascii=False, indent=2, allow_nan=False)
            f.write("\n")
    except (ValueError, KeyError, TypeError, OSError) as e:
        parser.exit(1, f"invalid_observation_or_output: {e}\n")


if __name__ == "__main__":
    main()
