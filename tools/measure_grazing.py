"""Join independent #100 Cycles, Studio raster and UE function receipts."""

import argparse
import json
import math
import re
import statistics
from pathlib import Path

from grazing_fixture import ANGLES, SAMPLES, cases, fixture, key, reference
from measure_optical_coupon import finite_rgb, measure, peak_width

LIMITS = {"cycles": 0.018, "studio_wgpu_plate": 0.003, "ue_function": 0.015}
STATIC_TRANSMISSION = {"100d", "100d-stretched"}
OPAQUE_LIMIT = 0.002
STATIC_RELATIVE_LIMIT = 0.25
STATIC_MIN_CONTRAST = 0.5
EXPECTED = {key(c): c for c in cases()}


def read_capture(path):
    # Keep every case and field unambiguous. A later duplicate must not
    # replace an earlier failed measurement before the gate sees it.
    def unique_fields(pairs):
        result = {}
        for name, value in pairs:
            if name in result:
                raise ValueError(f"duplicate JSON key {name!r} in {path}")
            result[name] = value
        return result

    def reject_nonfinite(token):
        raise ValueError(f"nonfinite JSON value {token!r} in {path}")

    def finite_float(token):
        value = float(token)
        if not math.isfinite(value):
            reject_nonfinite(token)
        return value

    return json.loads(path.read_bytes(), object_pairs_hook=unique_fields,
                      parse_constant=reject_nonfinite, parse_float=finite_float)


def read_ue(log):
    rows = {}
    for label, mu, rgb in re.findall(
        r"REACHIN_UE69_LINEAR grazing-(\S+) n\.v=(\S+) expected=\S+ actual=\(([^)]+)\)", log
    ):
        if label in rows:
            raise ValueError("duplicate UE probe " + label)
        name, angle = label.rsplit("-", 1)
        if (
            name not in SAMPLES
            or int(angle) not in ANGLES
            or not math.isclose(float(mu), math.cos(math.radians(int(angle))), abs_tol=1e-6)
        ):
            raise ValueError("invalid UE incidence " + label)
        rows[label] = finite_rgb(list(map(float, rgb.split())), label)
    if set(rows) != {f"{name}-{angle}" for name in SAMPLES for angle in ANGLES}:
        raise ValueError("incomplete UE sweep")
    return rows


def validate_pair(pair, host):
    scene, digest = fixture()
    for doc in pair:
        if (
            doc["fixture"] != digest
            or doc["host"] != host
            or doc["space"] != "linear_rec709"
            or set(doc["rows"]) != set(EXPECTED)
        ):
            raise ValueError("fixture, capture space, host or sweep mismatch")
    a, b = pair
    if a["adapter"] != b["adapter"]:
        raise ValueError("adapter drift")
    if host == "cycles":
        for doc in pair:
            for label, (_, axis, v, l, _) in EXPECTED.items():
                for role, angle in (("camera", v), ("light", l)):
                    rad = math.radians(angle)
                    d = scene[role + "_distance_m"]
                    x = d * math.sin(rad)
                    pos = [x, 0.0] if axis == "u" else [0.0, x]
                    pos.append(d * math.cos(rad))
                    actual = doc["rows"][label][role + "_m"]
                    if not all(abs(a - b) < 1e-5 for a, b in zip(actual, pos, strict=True)):
                        raise ValueError("camera or light mismatch " + label)
        if (
            a["seed"] == b["seed"]
            or a["exposure"] != 0
            or b["exposure"] != 0
            or a["samples"] != b["samples"]
            or a["version"] != b["version"]
        ):
            raise ValueError("expected two Cycles seeds with matched settings")
    elif a["backend"] != b["backend"]:
        raise ValueError("backend drift")


def finite_gain_pair(samples, context):
    # A background difference may have a signed sampling residual.
    if not isinstance(samples, (list, tuple)) or len(samples) != 2 or any(
        not isinstance(rgb, (list, tuple))
        or len(rgb) != 3
        or any(type(v) not in (int, float) or not math.isfinite(v) for v in rgb)
        for rgb in samples
    ):
        raise ValueError(f"{context}: expected two finite linear RGB gains")
    return samples


def gain_stats(samples, expected, host, label, *, name, opaque_samples=None):
    context = f"{host} {label}"
    finite_gain_pair(samples, context)
    if not math.isfinite(expected) or expected < 0:
        raise ValueError(f"{context}: invalid reference gain")
    limit = LIMITS[host]
    if name == "opaque":
        if expected != 0:
            raise ValueError(f"{context}: opaque reference must be zero")
        limit = OPAQUE_LIMIT
    elif name in STATIC_TRANSMISSION:
        if expected == 0:
            raise ValueError(f"{context}: expected detectable positive static reference")
        limit = min(limit, STATIC_RELATIVE_LIMIT * expected)

    max_error = max(abs(v - expected) for rgb in samples for v in rgb)
    if max_error > limit:
        raise ValueError(f"{context} gain mismatch {samples} vs {expected} (limit {limit})")
    result = {
        "gain_rgb": samples,
        "max_error": max_error,
        "repeat_range": max(abs(a - b) for a, b in zip(*samples, strict=True)),
    }
    if name in STATIC_TRANSMISSION:
        finite_gain_pair(opaque_samples, context + " matched opaque")
        if any(abs(v) > OPAQUE_LIMIT for rgb in opaque_samples for v in rgb):
            raise ValueError(f"{context}: matched opaque exceeds {OPAQUE_LIMIT}")
        contrast = min(
            v - b
            for rgb, opaque in zip(samples, opaque_samples, strict=True)
            for v, b in zip(rgb, opaque, strict=True)
        )
        if contrast < STATIC_MIN_CONTRAST * expected:
            raise ValueError(f"{context}: weak gain indistinguishable from matched opaque")
        result["min_contrast_over_matched_opaque"] = contrast
    return result


def lobes(rows):
    result = {}
    for axis in ("u", "v"):
        for sweep in ("view", "light"):
            points = sorted(
                (v if sweep == "view" else l, rows[label]["direct_glossy_over_gray"])
                for label, (name, a, v, l, layers) in EXPECTED.items()
                if name == "coupon"
                and a == axis
                and layers == 1
                and (l == 30 if sweep == "view" else v == -30)
            )
            peak = peak_width(*zip(*points, strict=True))
            mirror = -30 if sweep == "view" else 30
            if abs(peak["peak_angle_deg"] - mirror) > 5 or peak["fwhm_deg"] is None:
                raise ValueError(f"unresolved {axis} {sweep} reflection")
            result[axis + "_" + sweep] = peak
    for sweep in ("view", "light"):
        if result["u_" + sweep]["fwhm_deg"] <= result["v_" + sweep]["fwhm_deg"]:
            raise ValueError("missing or reversed directional response")
    return result


def compare(cycles, studio, ue):
    profiles = {}
    observations = {}
    for host, pair in (("cycles", cycles), ("studio_wgpu_plate", studio)):
        validate_pair(pair, host)
        measurements = []
        for doc in pair:
            run = {label: measure(row, label) for label, row in doc["rows"].items()}
            if any(m["direct_glossy_over_gray"] is None for m in run.values()):
                raise ValueError("missing direct specular pass")
            measurements.append(run)
        profiles[host] = [lobes(r) for r in measurements]
        for label, (name, axis, v, l, layers) in EXPECTED.items():
            ref = reference(name, v, layers)
            if host == "studio_wgpu_plate" and not all(
                abs(doc["rows"][label]["cpu_gain"] - ref["gain"]) < 1e-5 for doc in pair
            ):
                raise ValueError("Rust reference mismatch " + label)
            row = observations.setdefault(
                label,
                {
                    "reference": ref,
                    "rgb8": SAMPLES[name],
                    "mu": math.cos(math.radians(v)),
                    "beta": 1.05,
                    "axis": axis,
                    "view_deg": v,
                    "light_deg": l,
                    "layers": layers,
                },
            )
            samples = [run[label] for run in measurements]
            opaque = None
            if name in STATIC_TRANSMISSION:
                opaque_key = key(("opaque", axis, v, l, layers))
                opaque = [run[opaque_key]["underlying_gain_rgb"] for run in measurements]
            row[host] = gain_stats(
                [s["underlying_gain_rgb"] for s in samples],
                ref["gain"],
                host,
                label,
                name=name,
                opaque_samples=opaque,
            )
            row[host]["measurements"] = samples
            row[host]["effective_opacity_rgb"] = [
                [1 - v for v in rgb] for rgb in row[host]["gain_rgb"]
            ]
            if layers == 1 and ref["mode"] == "dynamic":
                row[host]["fiber_after_hole_subtraction_rgb"] = [
                    [v - ref["hole"] for v in rgb] for rgb in row[host]["gain_rgb"]
                ]
    # The UE graph only consumes a scalar cosine. Never duplicate it as a second azimuth.
    probes = {}
    for name in SAMPLES:
        for angle in ANGLES:
            label = f"{name}-{angle}"
            opaque = [run[f"opaque-{angle}"] for run in ue] if name in STATIC_TRANSMISSION else None
            probes[label] = gain_stats(
                [run[label] for run in ue],
                reference(name, angle)["gain"],
                "ue_function",
                label,
                name=name,
                opaque_samples=opaque,
            )
    stats = {}
    for host in LIMITS:
        points = (
            list(probes.values())
            if host == "ue_function"
            else [row[host] for row in observations.values()]
        )
        stats[host] = {
            "count": len(points),
            "max_error": max(p["max_error"] for p in points),
            "max_repeat_range": max(p["repeat_range"] for p in points),
        }
    comparison = {}
    for scan in profiles["cycles"][0]:

        def average(host, metric, scan=scan):
            return statistics.mean(run[scan][metric] for run in profiles[host])

        width = average("studio_wgpu_plate", "fwhm_deg") - average("cycles", "fwhm_deg")
        peak = average("studio_wgpu_plate", "peak") / average("cycles", "peak") - 1
        comparison[scan] = {
            "width_delta_deg": width,
            "relative_peak_delta": peak,
            "within_diagnostic_limits": abs(width) <= 5 and abs(peak) <= 0.15,
        }
    return {
        "reflection_comparison": comparison,
        "fixture": fixture()[1],
        "runs": [{k: v for k, v in doc.items() if k != "rows"} for doc in cycles + studio],
        "gain_tolerances": LIMITS,
        "weak_transmission_gate": {
            "samples": sorted(STATIC_TRANSMISSION),
            "max_relative_error": STATIC_RELATIVE_LIMIT,
            "matched_opaque_max_abs_gain": OPAQUE_LIMIT,
            "min_opaque_contrast_as_fraction_of_reference": STATIC_MIN_CONTRAST,
            "full_85_policy": "absolute_error_only_not_a_signal_detection_gate",
        },
        "stats": stats,
        "profiles": profiles,
        "ue_function": probes,
        "rows": observations,
        "status": "controlled_planar_diagnostic_only",
    }


def plot(report):
    parts = ['<svg viewBox="0 0 920 248" role="img" aria-label="固定入射角下的透过量与镜面响应">']
    for offset, title, labels in [
        (0, "Cycles · U 向透过量", ("20d", "20d-stretched", "100d", "100d-stretched")),
        (460, "固定 30° 入射 · 归一化镜面", ("Cycles U", "Cycles V", "Studio U", "Studio V")),
    ]:
        parts.append(
            f'<g transform="translate({offset},0)" font-size="12" fill="#203653"><text x="42" y="19" font-size="15">{title}</text>'
        )
        ceiling = 1.5 if offset else 1
        for i in range(4):
            y = 192 - 50 * i
            parts.append(
                f'<path d="M42 {y}H431" stroke="#d7dfe8"/><text x="5" y="{y + 4}">{i * ceiling / 3:.2f}</text>'
            )
        start = -65 if offset else 0

        def sx(v, start=start):
            return 42 + 389 * (v - start) / (85 - start)

        for v in (-65, -30, 0, 45, 85) if offset else ANGLES:
            parts.append(f'<text x="{sx(v)}" y="209" text-anchor="middle">{v}°</text>')
        for i, label in enumerate(labels):
            color = ("#00786d", "#be5833", "#5a52aa", "#a73277")[i]
            points = []
            for name, axis, v, l, layers in cases():
                if l != 30 or layers != 1:
                    continue
                row = report["rows"][key((name, axis, v, l, layers))]
                if offset and name == "coupon" and axis == ("u", "v")[i % 2]:
                    host = ("cycles", "studio_wgpu_plate")[i // 2]
                    value = statistics.mean(
                        r["direct_glossy_over_gray"] for r in row[host]["measurements"]
                    )
                elif not offset and name == label and axis == "u":
                    value = statistics.mean(
                        statistics.mean(rgb) for rgb in row["cycles"]["gain_rgb"]
                    )
                else:
                    continue
                points.append((sx(v), 192 - value * 150 / ceiling))
            coords = " ".join(f"{x:.2f},{y:.2f}" for x, y in sorted(points))
            parts.append(
                f'<polyline points="{coords}" stroke="{color}" stroke-width="2" fill="none"/>'
            )
            parts.append(f'<text x="{16 + 107 * i}" y="235" fill="{color}">● {label}</text>')
        parts.append("</g>")
    return "".join(parts) + "</svg>"


def page(report):
    lines = [
        '<!doctype html><html lang="zh"><meta charset="utf-8"><title>掠射角对照</title>',
        "<style>body{max-width:950px;margin:4% auto;color:#192f43;font:16px system-ui}table{border-collapse:collapse;width:100%}th,td{text-align:right;padding:8px;border-bottom:1px solid #dae2ea}th:first-child{text-align:left}td{font-variant-numeric:tabular-nums}</style>",
        '<h1>掠射角 · 线性样片</h1><p>Cycles 加权镜面与 Studio 离屏 GGX 均除以各自灰卡。UE 仅验证原生遮挡函数。<a href="summary.json">完整数据</a></p>',
        plot(report),
        "<h2>反射峰与半高宽</h2><table><tr><th>宿主与扫描</th><th>峰位 °</th><th>归一化峰值</th><th>半高宽 °</th><th>重复宽度差 °</th></tr>",
    ]
    for host, (a, b) in report["profiles"].items():
        for label, x in a.items():
            y = b[label]
            lines.append(
                f"<tr><th>{host} · {label}</th><td>{x['peak_angle_deg']}</td><td>{x['peak']:.3f}</td><td>{x['fwhm_deg']:.2f}</td><td>{abs(x['fwhm_deg'] - y['fwhm_deg']):.3f}</td></tr>"
            )
    lines.append(
        "</table><h2>固定 30° 入射 · 单层透过量</h2><p>孔隙和纤维列来自参考公式。宿主列为两次 RGB 的均值。100D 静态透过量逐运行对照同角度的实测不透明样片。full 在 85° 只验绝对误差，不判定可分辨的透过信号。</p>"
    )
    for name in SAMPLES:
        lines.append(
            f"<h3>{name} · {SAMPLES[name]}</h3><table><tr><th>视角</th><th>孔隙</th><th>纤维</th><th>参考</th><th>Cycles U / V</th><th>Studio U / V</th><th>UE</th></tr>"
        )
        for angle in ANGLES:
            ref = reference(name, angle)

            def value(sample):
                return f"{statistics.mean(v for rgb in sample['gain_rgb'] for v in rgb):.4f}"

            values = [f"{angle}°"]
            for field in ("hole", "fiber", "gain"):
                values.append("—" if ref[field] is None else f"{ref[field]:.4f}")
            for host in ("cycles", "studio_wgpu_plate"):
                values.append(
                    " / ".join(
                        value(report["rows"][key((name, a, angle, 30, 1))][host])
                        for a in ("u", "v")
                    )
                )
            values.append(value(report["ue_function"][f"{name}-{angle}"]))
            lines.append("<tr><td>" + "</td><td>".join(values) + "</td></tr>")
        lines.append("</table>")
    return "\n".join(lines) + "</html>"


def main():
    parser = argparse.ArgumentParser()
    for host in ("cycles", "studio", "ue"):
        parser.add_argument("--" + host, type=Path, nargs=2, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    paths = args.cycles + args.studio + args.ue
    if len({p.resolve() for p in paths}) != 6:
        parser.error("provide independent runs")
    result = compare(
        [read_capture(p) for p in args.cycles],
        [read_capture(p) for p in args.studio],
        [read_ue(p.read_text("utf8")) for p in args.ue],
    )
    args.out.mkdir(parents=True, exist_ok=False)
    (args.out / "summary.json").write_text(json.dumps(result, indent=2, allow_nan=False))
    (args.out / "summary.html").write_text(page(result), encoding="utf8")
    print(result["stats"])


if __name__ == "__main__":
    main()
