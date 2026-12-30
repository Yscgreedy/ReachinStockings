"""Image I/O, contact-sheet rendering, and Markdown report formatting helpers."""

from __future__ import annotations

from pathlib import Path
from typing import Any


def load_rgb_bytes(png_path: Path) -> tuple[bytes, int, int]:
    from PIL import Image

    with Image.open(png_path) as im:
        rgb = im.convert("RGB")
        return rgb.tobytes(), rgb.width, rgb.height


def write_3col_contact_sheet(
    columns: list[tuple[str, Path | None, str]],
    rois: list[dict[str, Any]],
    width: int,
    height: int,
    out_plain: Path,
    out_rois: Path,
) -> None:
    from PIL import Image, ImageDraw

    pad = 12
    header_h = 36
    canvas_w = width * 3 + pad * 4
    canvas_h = header_h + height + pad * 2

    def build(draw_rois: bool) -> Image.Image:
        canvas = Image.new("RGB", (canvas_w, canvas_h), (24, 26, 32))
        draw = ImageDraw.Draw(canvas)
        for idx, (label, png_path, fallback_text) in enumerate(columns):
            x0 = pad + idx * (width + pad)
            y0 = header_h
            draw.text((x0 + 6, 10), label, fill=(230, 234, 242))
            if png_path is not None and png_path.is_file():
                with Image.open(png_path) as im:
                    panel = im.convert("RGB").resize((width, height))
                canvas.paste(panel, (x0, y0))
                if draw_rois:
                    palette = [
                        (96, 210, 255),
                        (120, 255, 160),
                        (255, 220, 100),
                        (255, 140, 120),
                        (220, 150, 255),
                    ]
                    for r_i, roi in enumerate(rois):
                        col = palette[r_i % len(palette)]
                        rx0 = x0 + roi["x"]
                        ry0 = y0 + roi["y"]
                        rx1 = rx0 + roi["width"]
                        ry1 = ry0 + roi["height"]
                        draw.rectangle((rx0, ry0, rx1, ry1), outline=col, width=2)
                        draw.text((rx0 + 3, max(y0 + 2, ry0 - 12)), roi["label"], fill=col)
            else:
                draw.rectangle((x0, y0, x0 + width, y0 + height), fill=(42, 44, 52), outline=(110, 115, 130))
                draw.text((x0 + 20, y0 + height // 2 - 8), fallback_text, fill=(210, 175, 120))
        return canvas

    build(False).save(out_plain)
    build(True).save(out_rois)


def format_markdown_report(report: dict[str, Any]) -> str:
    lines: list[str] = [
        "# Blender 与 Studio 分层对照报告 (`reachin.blender-studio-comparison.v1`)",
        "",
        f"- **总体状态**: `{report.get('status', 'partial')}`",
        f"- **Git Commit**: `{report['environment']['git_commit']}`（tracked: `{report['environment'].get('git_tracked_state', 'unknown')}`）",
        f"- **Core build provenance**: `{report['environment'].get('binary_source', 'unknown')}`",
        f"- **OS / Arch**: `{report['environment']['platform']}`",
        f"- **Rustc**: `{report['environment']['rustc_version']}`",
        f"- **Blender**: `{report['environment']['blender_version']}`",
        f"- **Studio GPU**: `{report['environment']['gpu_adapter']}` (`{report['environment']['gpu_status']}`)",
        f"- **Core ABI**: `{report['environment']['core_abi']}`",
        "",
        "## 非等价项说明（灯光 / 着色器 / 色彩变换）",
        "",
        "| 类别 | Studio | Blender Cycles | 影响 |",
        "| --- | --- | --- | --- |",
    ]
    for ne in report["scene"]["non_equivalences"]:
        lines.append(f"| `{ne['category']}` | {ne['studio']} | {ne['blender_cycles']} | {ne['impact']} |")

    for s in report["samples"]:
        lines.extend(
            [
                "",
                f"## 样本：`{s['id']}` — {s['label']}",
                "",
                f"- **第 1 层 (`#60` 配方与几何数据)**: `{s['layer1']['status']}`"
                f"（max pos err: `{s['layer1'].get('max_position_err_m', 'n/a')}`, "
                f"max optics RGB8 err: `{s['layer1'].get('max_optics_rgb8_err', 'n/a')}`）",
                f"- **第 2 层 (`#62` 线性光学响应)**: `{s['layer2']['status']}`"
                f"（max Cycles err: `{s['layer2'].get('max_cycles_transmittance_err', 'n/a')}`, "
                f"Studio GPU parity: `{s['layer2'].get('studio_gpu_parity_status', 'unverified')}`）",
                f"- **第 3 层 (成片与腿部区域指标)**: `{s['layer3']['status']}`",
                "",
                "### 第 2 层：小腿 Optics V1 线性透射率",
                "",
                "| 视角 | CPU `#62` | Legacy GLB Cycles | Native Plugin Cycles |",
                "| --- | ---: | ---: | ---: |",
            ]
        )
        cpu_t = s["layer2"].get("cpu_transmittance_by_angle_deg") or {}
        leg_t = ((s["layer2"].get("columns") or {}).get("legacy_glb") or {}).get("transmittance_by_angle_deg") or {}
        nat_t = ((s["layer2"].get("columns") or {}).get("native_plugin") or {}).get("transmittance_by_angle_deg") or {}
        for k in ("0", "60", "75"):
            cv = f"{cpu_t[k]:.5f}" if k in cpu_t else "n/a"
            lv = f"{leg_t[k]:.5f}" if k in leg_t else "unverified"
            nv = f"{nat_t[k]:.5f}" if k in nat_t else "unverified"
            lines.append(f"| `{k}°` | `{cv}` | `{lv}` | `{nv}` |")

        lines.extend(
            [
                "",
                "### 第 3 层：腿部区域（透肤 / 轮廓 / 高光宽度）",
                "",
                "| 栏位 | 区域 | 腿宽(px) | 表观透射率 | 轮廓边缘/中心比 | 高光 FWHM(px) | 峰值/中位比 |",
                "| --- | --- | ---: | ---: | ---: | ---: | ---: |",
            ]
        )
        for col_name in ("legacy_glb", "native_plugin", "studio_gpu"):
            regs = (s["layer3"].get("regions_by_column") or {}).get(col_name)
            if not regs:
                lines.append(f"| `{col_name}` | all | — | unverified | unverified | unverified | unverified |")
                continue
            for r in regs:
                lines.append(
                    f"| `{col_name}` | `{r['label']}` | {r['mean_leg_width_px']:.1f} | "
                    f"{r['sheerness']['apparent_linear_transmittance']:.4f} | "
                    f"{r['silhouette']['edge_over_center_ratio']:.4f} | "
                    f"{r['highlight_width']['fwhm_px']:.1f} | "
                    f"{r['highlight_width']['peak_to_median_ratio']:.2f} |"
                )

        if s.get("contact_sheet_png"):
            lines.extend(["", f"三栏对照图：`{s['contact_sheet_png']}` · 带 ROI：`{s['contact_sheet_rois_png']}`"])
        lines.extend(["", "**未实测项**：" + "；".join(s["unmeasured_items"])])

    lines.extend(
        [
            "",
            "## 故意引入错误的失败用例",
            "",
            "| 用例 ID | 层级 | 注入故障 | 是否成功拦截 |",
            "| --- | --- | --- | --- |",
        ]
    )
    for fc in report["fault_injection_checks"]:
        ok = "PASS (已拦截)" if fc["triggered_failure"] else "FAIL (未拦截)"
        lines.append(f"| `{fc['id']}` | L{fc['layer']} | {fc['injected_fault']} | {ok} |")

    return "\n".join(lines) + "\n"
