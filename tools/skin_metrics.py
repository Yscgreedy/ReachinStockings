"""Direct-light edge measurement for the synthetic #232 receiver."""

import argparse
import hashlib
import itertools
import json
import math
import re
import statistics
from pathlib import Path


REGION_NAMES = ("thigh", "knee", "calf", "ankle", "instep")
VIEW_BANDS = ("front", "middle", "rim")
REQUIRED_ZONES = {(name, band) for name in REGION_NAMES for band in VIEW_BANDS}
MIN_REGION_PIXELS = 8
SAMPLE_STRETCHES = tuple(
    (sample, hoop, axial)
    for sample in ("black_20d", "opaque_100d")
    for hoop, axial in ((1, 1), (1.5, 1.25))
)


def edge(profile, step_mm):
    """Use plateaus on both sides and interpolate first downward crossings."""
    if (
        len(profile) < 32
        or not math.isfinite(step_mm)
        or step_mm <= 0
        or not all(math.isfinite(x) for x in profile)
    ):
        raise ValueError("invalid linear edge profile")
    n = len(profile)
    window = n // 8
    hi = statistics.median(profile[:window])
    lo = statistics.median(profile[-window:])
    if hi - lo < 0.02:
        return None
    positions = []
    for f in (0.9, 0.5, 0.1):
        threshold = lo + f * (hi - lo)
        for i, (a, b) in enumerate(itertools.pairwise(profile)):
            if a >= threshold > b:
                positions.append((i + 0.5 + (a - threshold) / (a - b) - n / 2) * step_mm)
                break
        else:
            return None
    return {
        "center_mm": positions[1],
        "blur_10_90_mm": positions[2] - positions[0],
        "lit": hi,
        "shaded": lo,
    }


def summary(report):
    """Validate the fixed light/gap/material/skin and region/view matrix."""
    cases = report["cases"]
    index = {case["key"]: case for case in cases}
    expected = {
        f"l{light}-g{gap}-r{material}-s{skin}": (light, gap, skin, *stretch)
        for light in range(2)
        for gap in (0, 1, 4)
        for material, stretch in enumerate(SAMPLE_STRETCHES)
        for skin in range(3)
    }
    if len(index) != len(cases) or set(index) != set(expected):
        raise ValueError("incomplete or duplicate capture")
    results = {}
    errors = []
    sparse = []
    for key, case in index.items():
        labels = ("light", "gap_mm", "skin", "sample", "hoop", "axial")
        if tuple(case.get(field) for field in labels) != expected[key]:
            raise ValueError(f"capture labels disagree with the fixed matrix: {key}")
        rows = {(row["region"], row["band"]): row for row in case["regions"]}
        if len(case["regions"]) != len(REQUIRED_ZONES) or set(rows) != REQUIRED_ZONES:
            raise ValueError(f"missing or duplicate region/view band: {key}")
        for (name, band), row in rows.items():
            label = f"{key}/{name}/{band}"
            accepted, dim = row.get("accepted"), row.get("dim")
            if any(type(count) is not int or count < 0 for count in (accepted, dim)):
                raise ValueError(f"invalid pixel counts: {label}")
            if accepted < MIN_REGION_PIXELS:
                sparse.append(f"{label}={accepted}")
                continue
            rgb = row["transmission_rgb"]
            if len(rgb) != 3 or not all(math.isfinite(v) for v in [*rgb, row["reference"]]):
                raise ValueError(f"invalid transmission: {label}")
            errors.append(max(abs(v - row["reference"]) for v in rgb))
            results[key, name, band] = statistics.mean(rgb)
    if sparse:
        sample = ", ".join(sparse[:6])
        raise ValueError(
            f"insufficient ROI coverage: {len(sparse)} required regions/view bands below "
            f"{MIN_REGION_PIXELS} valid pixels ({sample})"
        )
    return results, errors


def skin_probe_tolerance(reference):
    """A positive near-black coupon must not pass as an opaque control."""
    if not math.isfinite(reference) or not 0.0 <= reference <= 1.0:
        raise ValueError("invalid UE transmission reference")
    return 0.002 if reference == 0 else min(0.015, 0.25 * reference)


def ue_probes(log, inputs):
    """Compare the production graph's float readback to the Rust reference."""
    found = {}
    for name, mu, rgb in re.findall(
        r"REACHIN_UE69_LINEAR skin-(\S+) n.v=(\S+) expected=\S+ actual=\(([^)]+)\)", log
    ):
        if name in found:
            raise ValueError("duplicate UE probe")
        found[name] = float(mu), list(map(float, rgb.split()))
    rows = []
    for angle, i in ((0, 1000), (60, 500)):
        references = {"hole": 1.0, "opaque": 0.0}
        for label, material in zip(
            ("20d", "20d-stretched", "100d", "100d-stretched"), inputs, strict=True
        ):
            references[label] = material["reference"][i]
        for label, ref in references.items():
            name = f"{label}-{angle}"
            mu, rgb = found.pop(name, (None, []))
            tolerance = skin_probe_tolerance(ref)
            if (
                mu != i / 1000
                or len(rgb) != 3
                or not all(math.isfinite(x) and abs(x - ref) <= tolerance for x in rgb)
            ):
                raise ValueError("missing or mismatched UE probe: " + name)
            if label == "opaque":
                opaque = rgb
            elif label != "hole" and (
                ref <= 0 or not all(value - dark >= 0.5 * ref for value, dark in zip(rgb, opaque))
            ):
                raise ValueError("UE probe not distinct from opaque: " + name)
            rows.append((name, ref, rgb))
    if found:
        raise ValueError("unexpected UE probes")
    return rows


CONTROLS = """
<style>
form{position:sticky;top:0;background:#eff5fa;padding:12px;display:flex;gap:12px;flex-wrap:wrap}
select{padding:5px;font-size:15px;border:1px solid #93adbb;border-radius:4px}
</style>
<form id="filters">
<label>灯位 <select id="light"><option>右前</option><option>左前</option></select></label>
<label>肤色 <select id="skin"><option>深</option><option selected>中</option><option>浅</option></select></label>
<label>分量 <select id="metric">
<option value="transmission_rgb">透过量</option><option value="delta_rgb">穿袜减裸肤</option>
<option value="shadow_delta_rgb">投影减裸肤</option><option value="skin_rgb">裸肤</option>
<option value="yarn_rgb">纤维黑底</option><option value="error_rgb">透过量减参考</option>
</select></label>
<label>通道 <select id="channel"><option>RGB 均值</option><option>R</option>
<option>G</option><option>B</option></select></label>
</form>
"""

SCRIPT = """
const element = id => document.getElementById(id)
function update() {
    const l = element('light').selectedIndex
    const s = element('skin').selectedIndex
    const field = element('metric').value
    const channel = element('channel').selectedIndex - 1
    for (const cell of document.querySelectorAll('[data-zone]')) {
        const [g,r,n,b] = cell.dataset.zone.split(' ')
        const row = readings['l'+l+'-g'+g+'-r'+r+'-s'+s][n+'-'+b]
        cell.style.background = ''
        cell.title = ''
        const rgb = row[field]
        const value = channel < 0 ? (rgb[0]+rgb[1]+rgb[2])/3 : rgb[channel]
        const fill = Math.min(100, Math.abs(value)*100) + '%'
        const color = value < 0 ? '#f7d6c2' : '#b9e4de'
        cell.textContent = value.toFixed(4)
        cell.style.background = 'linear-gradient(90deg,'+color+' '+fill+', white '+fill+')'
        cell.title = rgb.map(v => v.toFixed(5)).join(' / ') + ' · ' +
                     row.view_deg.toFixed(1)+'° · '+row.accepted+' px'
    }
}
element('filters').addEventListener('change', update)
update()
"""


def write_page(directory, ue_log=None, inputs=None):
    report = json.loads((directory / "report.json").read_bytes())
    _, errors = summary(report)
    readings = {
        case["key"]: {r["region"] + "-" + r["band"]: r for r in case["regions"]}
        for case in report["cases"]
    }
    lines = [
        '<!doctype html><html lang="zh"><meta charset="utf-8"><title>透肤对照</title>',
        (
            "<style>body{margin:4% auto;max-width:920px;font:16px system-ui;color:#243147}"
            "table{border-collapse:collapse;width:100%}td,th{padding:8px;text-align:right;"
            "border-bottom:1px solid #dde4ef}th:first-child{text-align:left}"
            "td{font-variant-numeric:tabular-nums}small{color:#526380}</style>"
        ),
        "<h1>透肤与投影 · Cycles</h1>",
        (
            "<p>合成人台与均匀应变。透过量取场景线性白底减黑底。"
            "绿色表示正值，橙色表示负值，色条在绝对值 1 处饱和。"
            f"每组区域与视角至少有 {MIN_REGION_PIXELS} 个有效像素。</p>"
        ),
        (
            f"<p>共 {len(errors)} 个有效观测，逐区域最大通道绝对误差的均值为 "
            f"{statistics.mean(errors):.4f}，最大值为 {max(errors):.4f}。</p>"
        ),
        (
            "<small>每列标注横向 × 轴向伸长比。悬停查看 RGB、视角与有效像素。"
            '同一材料的黑白底在三种肤色间复用。<a href="report.json">原始报告</a></small>'
        ),
        CONTROLS,
    ]
    for gap in (0, 1, 4):
        lines.append(
            f"<h2>名义间隙 {gap} mm</h2><table><tr><th>区域</th>"
            "<th>20D 1×1</th><th>20D 1.5×1.25</th><th>100D 1×1</th><th>100D 1.5×1.25</th></tr>"
        )
        for n, label in zip(
            ("thigh", "knee", "calf", "ankle", "instep"), ["大腿", "膝盖", "小腿", "脚踝", "脚背"]
        ):
            for b, side in zip(("front", "middle", "rim"), ("正面", "过渡", "轮廓")):
                lines.append(f"<tr><th>{label} · {side}</th>")
                for r in range(4):
                    lines.append(f'<td data-zone="{gap} {r} {n} {b}"></td>')
                lines.append("</tr>")
        lines.append("</table>")
    lines.append(
        "<h2>独立平面 · 投影边沿</h2><table><tr><th>样品</th><th>位置 mm</th><th>10–90% 宽度 mm</th></tr>"
    )
    for r, label in ((0, "20D"), (2, "100D")):
        for gap in (0, 1, 4):
            m = report["plane"]["edges"][f"edge-r{r}-g{gap}"]
            lines.append(
                f"<tr><th>{label} · {gap} mm</th><td>{m['center_mm']:.3f}</td>"
                f"<td>{m['blur_10_90_mm']:.3f}</td></tr>"
            )
    lines.append("</table>")
    if ue_log:
        if (
            inputs is None
            or hashlib.sha256(inputs.read_bytes()).hexdigest() != report["inputs_sha256"]
        ):
            raise ValueError("UE comparison requires matching Rust inputs")
        probes = ue_probes(ue_log.read_text(encoding="utf8"), json.loads(inputs.read_bytes()))
        lines.append(
            "<h2>UE · 原生透射函数</h2><p>仅验证 0° 与 60° 材质函数。全腿与投影尚未测量。</p>"
        )
        lines.append("<table><tr><th>样品和角度</th><th>Rust</th><th>GPU 线性 RGB</th></tr>")
        for label, ref, rgb in probes:
            values = " / ".join(f"{v:.7f}" for v in rgb)
            lines.append(f"<tr><th>{label}</th><td>{ref:.7f}</td><td>{values}</td></tr>")
        lines.append("</table>")
    lines.append(
        "<script>const readings = "
        + json.dumps(readings, allow_nan=False)
        + "\n"
        + SCRIPT
        + "</script></html>"
    )
    (directory / "summary.html").write_text("\n".join(lines), encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    parser.add_argument("--ue-log", type=Path)
    parser.add_argument("--inputs", type=Path)
    args = parser.parse_args()
    write_page(args.directory, args.ue_log, args.inputs)
