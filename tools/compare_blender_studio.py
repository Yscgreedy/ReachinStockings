# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13"]
# ///
"""Reproducible 3-column layered comparison runner for Issue #67.

Compares:
  1. Legacy GLB import (`import_blender.py` in Blender Cycles)
  2. Native Blender plugin (`reachin_stockings` via `libreachin_ffi` in Blender Cycles)
  3. Studio GPU (`reachin-gpu` `optical_parity` + `optical_diagnostic`)

Across 3 strict layers:
  Layer 1: #60 recipe & geometry/material contract readback
  Layer 2: #62 linear optical response (transmittance at 0/60/75 deg & specular)
  Layer 3: Beauty renders with per-leg-region sheerness, silhouette, & highlight width
"""

from __future__ import annotations

import argparse
import copy
import ctypes
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[1]
SCENE_JSON = REPO_ROOT / "validation" / "comparison-v1" / "scene.json"
ASSET_V1_FIXTURE = REPO_ROOT / "validation" / "asset-v1"
BUNDLED_OBJ = REPO_ROOT / "crates" / "reachin-body" / "assets" / "mannequins" / "cc0_female_lower.obj"


# ---------------------------------------------------------------------------
# Pure-Python math, ROI projection, metrics, validation, and fault injection
# (Must remain importable with Python stdlib only for CI unit tests.)
# ---------------------------------------------------------------------------

def srgb_to_linear(c: float) -> float:
    c = max(0.0, min(1.0, float(c)))
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def linear_luma_from_rgb8(rgb: tuple[int, int, int] | list[int]) -> float:
    r = srgb_to_linear(rgb[0] / 255.0)
    g = srgb_to_linear(rgb[1] / 255.0)
    b = srgb_to_linear(rgb[2] / 255.0)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def _vec_sub(a: list[float], b: list[float]) -> list[float]:
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]


def _vec_cross(a: list[float], b: list[float]) -> list[float]:
    return [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]


def _vec_dot(a: list[float], b: list[float]) -> float:
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def _vec_norm(a: list[float]) -> list[float]:
    n = math.sqrt(_vec_dot(a, a))
    return [0.0, 0.0, 0.0] if n == 0.0 else [a[0] / n, a[1] / n, a[2] / n]


def orbit_eye_m(cam_cfg: dict[str, Any]) -> list[float]:
    tx, ty, tz = (float(v) for v in cam_cfg["target_m"])
    yaw = float(cam_cfg["yaw_rad"])
    pitch = float(cam_cfg["pitch_rad"])
    dist = float(cam_cfg["distance_m"])
    cp = math.cos(pitch)
    return [
        tx + dist * cp * math.sin(yaw),
        ty + dist * math.sin(pitch),
        tz + dist * cp * math.cos(yaw),
    ]


def project_point_y_up(
    pt: list[float], cam_cfg: dict[str, Any], width: int, height: int
) -> tuple[float, float]:
    """Project a RH Y-up world point into top-left pixel coordinates matching OrbitCamera."""
    eye = orbit_eye_m(cam_cfg)
    target = [float(v) for v in cam_cfg["target_m"]]
    fwd = _vec_norm(_vec_sub(target, eye))
    right = _vec_norm(_vec_cross(fwd, [0.0, 1.0, 0.0]))
    up = _vec_cross(right, fwd)
    rel = _vec_sub(pt, eye)
    cx = _vec_dot(rel, right)
    cy = _vec_dot(rel, up)
    cz = _vec_dot(rel, fwd)
    if cz <= 1e-6:
        raise ValueError(f"Point {pt} is behind camera")
    half_h = math.tan(math.radians(float(cam_cfg["vertical_fov_deg"])) * 0.5)
    aspect = float(width) / float(height)
    ndc_x = cx / (cz * half_h * aspect)
    ndc_y = cy / (cz * half_h)
    px = (ndc_x * 0.5 + 0.5) * width
    py = (0.5 - ndc_y * 0.5) * height
    return (px, py)


def compute_projected_leg_rois(
    expected_samples: list[dict[str, Any]],
    cam_cfg: dict[str, Any],
    width: int,
    height: int,
) -> list[dict[str, Any]]:
    """Compute fixed anatomical leg ROIs from #60 3D corner positions.

    Uses the closer front-facing leg (`positive_x` for yaw > 0) and projects a
    clean box wide enough to cover the full leg silhouette + small margin.
    """
    side = "positive_x" if float(cam_cfg.get("yaw_rad", 0.0)) >= 0.0 else "negative_x"
    by_region: dict[str, dict[str, Any]] = {}
    for s in expected_samples:
        if s["side"] == side:
            by_region[s["region"]] = s

    # World-space lateral half-widths and vertical half-heights per region (in metres)
    # chosen generously so each box captures the full leg silhouette in that band.
    extents_m = {
        "ankle": (0.065, 0.032),
        "calf": (0.085, 0.042),
        "knee": (0.085, 0.038),
        "thigh": (0.105, 0.042),
        "welt": (0.110, 0.028),
    }

    rois: list[dict[str, Any]] = []
    for region in ("ankle", "calf", "knee", "thigh", "welt"):
        pt = list(by_region[region]["position_m"])
        hw, hh = extents_m[region]
        cx, cy = project_point_y_up(pt, cam_cfg, width, height)
        x_lo, _ = project_point_y_up([pt[0] - hw, pt[1], pt[2]], cam_cfg, width, height)
        x_hi, _ = project_point_y_up([pt[0] + hw, pt[1], pt[2]], cam_cfg, width, height)
        _, y_top = project_point_y_up([pt[0], pt[1] + hh, pt[2]], cam_cfg, width, height)
        _, y_bot = project_point_y_up([pt[0], pt[1] - hh, pt[2]], cam_cfg, width, height)

        rx0 = max(0, min(width - 8, int(round(min(x_lo, x_hi)))))
        rx1 = max(rx0 + 8, min(width, int(round(max(x_lo, x_hi)))))
        ry0 = max(0, min(height - 8, int(round(min(y_top, y_bot)))))
        ry1 = max(ry0 + 8, min(height, int(round(max(y_top, y_bot)))))

        rois.append(
            {
                "label": region,
                "side": side,
                "anchor_px": [round(cx, 1), round(cy, 1)],
                "x": rx0,
                "y": ry0,
                "width": rx1 - rx0,
                "height": ry1 - ry0,
            }
        )
    return rois


def analyze_leg_region_rgb(
    bare_rgb: bytes | bytearray | list[int],
    stocking_rgb: bytes | bytearray | list[int],
    width: int,
    height: int,
    roi: dict[str, Any],
    bg_luma_tol: float = 0.015,
) -> dict[str, Any]:
    """Compute sheerness, silhouette/edge behavior, and highlight FWHM inside an ROI.

    `bare_rgb` and `stocking_rgb` are tightly packed RGB8 arrays (len == width*height*3).
    """
    rx0 = int(roi["x"])
    ry0 = int(roi["y"])
    rw = int(roi["width"])
    rh = int(roi["height"])
    if rx0 < 0 or ry0 < 0 or rx0 + rw > width or ry0 + rh > height or rw <= 0 or rh <= 0:
        raise ValueError(f"ROI out of bounds: {roi} for {width}x{height}")

    # Estimate background linear luma from the median of the ROI's outer-most border columns.
    border_lumas: list[float] = []
    for y in range(ry0, ry0 + rh):
        for x in (rx0, rx0 + 1, rx0 + rw - 2, rx0 + rw - 1):
            if 0 <= x < width:
                i = (y * width + x) * 3
                border_lumas.append(linear_luma_from_rgb8(bare_rgb[i : i + 3]))
    bg_luma = statistics.median(border_lumas) if border_lumas else 0.0

    # Identify leg pixels where bare leg differs from background or stocking differs from bare.
    changed_pixels = 0
    leg_bare_luma_sum = 0.0
    leg_stock_luma_sum = 0.0
    leg_pixel_count = 0
    delta_srgb_sum = [0.0, 0.0, 0.0]

    center_bare_sum = 0.0
    center_stock_sum = 0.0
    center_count = 0
    edge_bare_sum = 0.0
    edge_stock_sum = 0.0
    edge_count = 0
    scanline_widths: list[int] = []

    # Collect normalized horizontal luminance profile across u in [-1, 1] using 41 bins.
    n_bins = 41
    profile_bins: list[list[float]] = [[] for _ in range(n_bins)]

    for y in range(ry0, ry0 + rh):
        row_leg_xs: list[int] = []
        for x in range(rx0, rx0 + rw):
            i = (y * width + x) * 3
            br, bg, bb = bare_rgb[i], bare_rgb[i + 1], bare_rgb[i + 2]
            sr, sg, sb = stocking_rgb[i], stocking_rgb[i + 1], stocking_rgb[i + 2]
            bl = linear_luma_from_rgb8((br, bg, bb))
            sl = linear_luma_from_rgb8((sr, sg, sb))
            diff_rgb = (br != sr) or (bg != sg) or (bb != sb)
            if diff_rgb:
                changed_pixels += 1
            if abs(bl - bg_luma) > bg_luma_tol or diff_rgb:
                row_leg_xs.append(x)
                leg_pixel_count += 1
                leg_bare_luma_sum += bl
                leg_stock_luma_sum += sl
                delta_srgb_sum[0] += sr - br
                delta_srgb_sum[1] += sg - bg
                delta_srgb_sum[2] += sb - bb

        if len(row_leg_xs) >= 8:
            x_min = row_leg_xs[0]
            x_max = row_leg_xs[-1]
            span = x_max - x_min
            if span >= 7:
                scanline_widths.append(span + 1)
                mid = 0.5 * (x_min + x_max)
                half = 0.5 * span
                for x in row_leg_xs:
                    u = (x - mid) / half  # -1..+1
                    i = (y * width + x) * 3
                    bl = linear_luma_from_rgb8(bare_rgb[i : i + 3])
                    sl = linear_luma_from_rgb8(stocking_rgb[i : i + 3])
                    b_idx = max(0, min(n_bins - 1, int(round((u + 1.0) * 0.5 * (n_bins - 1)))))
                    profile_bins[b_idx].append(sl)
                    au = abs(u)
                    if au <= 0.35:
                        center_bare_sum += bl
                        center_stock_sum += sl
                        center_count += 1
                    elif 0.65 <= au <= 0.95:
                        edge_bare_sum += bl
                        edge_stock_sum += sl
                        edge_count += 1

    if leg_pixel_count == 0:
        return {
            "label": roi["label"],
            "pixel_count": rw * rh,
            "leg_pixel_count": 0,
            "changed_pixel_count": changed_pixels,
            "mean_leg_width_px": 0.0,
            "sheerness": {
                "bare_mean_linear_luma": 0.0,
                "stocking_mean_linear_luma": 0.0,
                "apparent_linear_transmittance": 0.0,
                "mean_delta_srgb": [0.0, 0.0, 0.0],
            },
            "silhouette": {
                "center_apparent_transmittance": 0.0,
                "edge_apparent_transmittance": 0.0,
                "edge_over_center_ratio": 0.0,
            },
            "highlight_width": {
                "peak_luma": 0.0,
                "median_luma": 0.0,
                "peak_to_median_ratio": 0.0,
                "fwhm_px": 0.0,
                "fwhm_leg_fraction": 0.0,
            },
        }

    bare_mean = leg_bare_luma_sum / leg_pixel_count
    stock_mean = leg_stock_luma_sum / leg_pixel_count
    apparent_t = stock_mean / max(bare_mean, 1e-6)
    mean_width = sum(scanline_widths) / len(scanline_widths) if scanline_widths else 0.0

    c_t = (center_stock_sum / max(center_bare_sum, 1e-6)) if center_count else apparent_t
    e_t = (edge_stock_sum / max(edge_bare_sum, 1e-6)) if edge_count else apparent_t
    edge_ratio = e_t / max(c_t, 1e-6)

    profile_vals = [sum(b) / len(b) for b in profile_bins if b]
    if profile_vals:
        peak_luma = max(profile_vals)
        med_luma = statistics.median(profile_vals)
        threshold = 0.5 * (peak_luma + med_luma)
        above_count = sum(1 for v in profile_vals if v >= threshold)
        fwhm_frac = above_count / max(1, len(profile_vals))
        fwhm_px = fwhm_frac * mean_width
    else:
        peak_luma = 0.0
        med_luma = 0.0
        fwhm_frac = 0.0
        fwhm_px = 0.0

    return {
        "label": roi["label"],
        "pixel_count": rw * rh,
        "leg_pixel_count": leg_pixel_count,
        "changed_pixel_count": changed_pixels,
        "mean_leg_width_px": round(mean_width, 2),
        "sheerness": {
            "bare_mean_linear_luma": round(bare_mean, 6),
            "stocking_mean_linear_luma": round(stock_mean, 6),
            "apparent_linear_transmittance": round(apparent_t, 6),
            "mean_delta_srgb": [round(s / leg_pixel_count, 3) for s in delta_srgb_sum],
        },
        "silhouette": {
            "center_apparent_transmittance": round(c_t, 6),
            "edge_apparent_transmittance": round(e_t, 6),
            "edge_over_center_ratio": round(edge_ratio, 6),
        },
        "highlight_width": {
            "peak_luma": round(peak_luma, 6),
            "median_luma": round(med_luma, 6),
            "peak_to_median_ratio": round(peak_luma / max(med_luma, 1e-6), 4),
            "fwhm_px": round(fwhm_px, 2),
            "fwhm_leg_fraction": round(fwhm_frac, 4),
        },
    }


LEG_REGIONS = ("ankle", "calf", "knee", "thigh", "welt")
EXPECTED_CORNER_KEYS = {(region, side) for region in LEG_REGIONS for side in ("negative_x", "positive_x")}
REQUIRED_WIRING = ("base_color_linked", "alpha_linked", "optics_alpha_linked", "normal_linked", "displacement_linked")


def _vec_max_abs_diff(a: list[float], b: list[float], dimensions: int) -> float:
    if len(a) != dimensions or len(b) != dimensions:
        return math.inf
    if not all(math.isfinite(x) for x in (*a, *b)):
        return math.inf
    return max(abs(x - y) for x, y in zip(a, b))


def evidence_status(passed: bool, observed: int, required: int) -> str:
    if not passed:
        return "failed"
    if observed == 0:
        return "unverified"
    return "verified" if observed == required else "partial"


def full_comparison_verified(
    *, blender_present: bool, gpu_status: str, fresh_build: bool,
    clean_unchanged_source: bool, all_samples: bool, legacy_checks: bool,
    live_fault: bool,
) -> bool:
    """Only a complete, versioned run qualifies for full comparison evidence."""
    return all((blender_present, gpu_status == "verified", fresh_build,
                clean_unchanged_source, all_samples, legacy_checks, live_fault))


def validate_layer1_parity(
    legacy_l1: dict[str, Any],
    native_l1: dict[str, Any],
    tol: dict[str, Any],
    frozen: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Compare the two host readbacks and, for the baseline, frozen #60 anchors."""
    errors: list[str] = []
    if int(legacy_l1["vertex_count"]) != int(native_l1["vertex_count"]):
        errors.append(
            f"vertex_count mismatch: legacy={legacy_l1['vertex_count']} vs native={native_l1['vertex_count']}"
        )
    if int(legacy_l1["triangles"]) != int(native_l1["triangles"]):
        errors.append(
            f"triangles mismatch: legacy={legacy_l1['triangles']} vs native={native_l1['triangles']}"
        )
    if _vec_max_abs_diff([legacy_l1["denier"]], [native_l1["denier"]], 1) > tol["material"]:
        errors.append(
            f"denier mismatch: legacy={legacy_l1.get('denier')} vs native={native_l1.get('denier')}"
        )

    # Compare corresponding sample corners (by region + side)
    legacy_map = {(s["region"], s["side"]): s for s in legacy_l1["samples"]}
    native_map = {(s["region"], s["side"]): s for s in native_l1["samples"]}
    for name, col, samples in (("legacy", legacy_l1, legacy_map), ("native", native_l1, native_map)):
        if set(samples) != EXPECTED_CORNER_KEYS or len(col["samples"]) != len(EXPECTED_CORNER_KEYS):
            errors.append(f"{name}: expected ten unique anatomical corner samples")
        if col.get("resolution") != 512:
            errors.append(f"{name}: expected the 512px Optics V1 and BaseColor textures")
    if frozen is not None:
        fixed_map = {(s["region"], s["side"]): s for s in frozen["samples"]}
        for name, col, samples in (("legacy", legacy_l1, legacy_map), ("native", native_l1, native_map)):
            for field in ("triangles", "resolution"):
                if col.get(field) != frozen[field]:
                    errors.append(f"{name}: frozen {field} mismatch")
            for key in sorted(fixed_map.keys() & samples.keys()):
                row, expected = samples[key], fixed_map[key]
                for field, dims in (("position_m", 3), ("normal", 3), ("uv", 2),
                                    ("optics_rgb8", 3), ("pixel", 2)):
                    if _vec_max_abs_diff(row[field], expected[field], dims) > tol.get(field, 0):
                        errors.append(f"{name} {key}: frozen {field} mismatch")
                if row["corner"] != expected["corner"] or abs(row["alpha8"] - expected["alpha8"]) > tol["alpha8"]:
                    errors.append(f"{name} {key}: frozen corner or alpha8 mismatch")
        for field in ("vertex_count", "index_crc32"):
            if native_l1.get(field) != frozen[field]:
                errors.append(f"native: frozen {field} mismatch")
        for name, col in (("legacy", legacy_l1), ("native", native_l1)):
            if _vec_max_abs_diff([col["denier"]], [frozen["material"]["denier"]], 1) > tol["material"]:
                errors.append(f"{name}: frozen denier mismatch")

    max_pos_err = 0.0
    max_nrm_err = 0.0
    max_uv_err = 0.0
    max_tan_err = 0.0
    max_opt_err = 0
    max_alpha_err = 0

    for key in sorted(legacy_map.keys() & native_map.keys()):
        ls, ns = legacy_map[key], native_map[key]
        pe = _vec_max_abs_diff(ls["position_m"], ns["position_m"], 3)
        ne = _vec_max_abs_diff(ls["normal"], ns["normal"], 3)
        ue = _vec_max_abs_diff(ls["uv"], ns["uv"], 2)
        te = _vec_max_abs_diff(ls["tangent"], ns["tangent"], 4)
        oe = _vec_max_abs_diff(ls["optics_rgb8"], ns["optics_rgb8"], 3)
        ae = abs(int(ls["alpha8"]) - int(ns["alpha8"]))
        max_pos_err = max(max_pos_err, pe)
        max_nrm_err = max(max_nrm_err, ne)
        max_uv_err = max(max_uv_err, ue)
        max_tan_err = max(max_tan_err, te)
        max_opt_err = max(max_opt_err, oe)
        max_alpha_err = max(max_alpha_err, ae)
        if pe > float(tol["position_m"]):
            errors.append(f"{key} position_m err {pe:.3e} > {tol['position_m']}")
        if ne > float(tol["normal"]):
            errors.append(f"{key} normal err {ne:.3e} > {tol['normal']}")
        if ue > float(tol["uv"]):
            errors.append(f"{key} uv err {ue:.3e} > {tol['uv']}")
        if te > tol["tangent"] or abs(ls["tangent"][3]) != 1 or abs(ns["tangent"][3]) != 1:
            errors.append(f"{key} Blender-recomputed tangent/sign mismatch")
        if ls["corner"] != ns["corner"] or ls["pixel"] != ns["pixel"]:
            errors.append(f"{key} corner or sampled pixel mismatch")
        if oe > int(tol["optics_rgb8"]):
            errors.append(f"{key} optics_rgb8 err {oe} > {tol['optics_rgb8']}")
        if ae > int(tol["alpha8"]):
            errors.append(f"{key} alpha8 err {ae} > {tol['alpha8']}")

    # Strict CRC32 check if legacy wasn't split by glTF importer vertices (note: Blender glTF
    # importer can reorder/split vertices at UV seams, so we record both CRC32 values and
    # strictly enforce native CRC32 against #60 asset_contract when present).
    crc_match = legacy_l1.get("index_crc32") == native_l1.get("index_crc32")

    for col_name, col in (("legacy_glb", legacy_l1), ("native_plugin", native_l1)):
        wiring = col.get("wiring") or {}
        if any(wiring.get(key) is not True for key in REQUIRED_WIRING):
            errors.append(f"{col_name} incomplete material wiring: {wiring}")

    if (native_l1.get("material") or {}).get("base_alpha_mode") != "CHANNEL_PACKED":
        errors.append("native_plugin BaseColor must keep RGB and alpha independent (CHANNEL_PACKED)")

    return {
        "passed": len(errors) == 0,
        "errors": errors,
        "max_position_err_m": max_pos_err,
        "max_normal_err": max_nrm_err,
        "max_uv_err": max_uv_err,
        "max_host_recomputed_tangent_err": max_tan_err,
        "max_optics_rgb8_err": max_opt_err,
        "max_alpha8_err": max_alpha_err,
        "legacy_index_crc32": legacy_l1.get("index_crc32"),
        "native_index_crc32": native_l1.get("index_crc32"),
        "crc32_identical": crc_match,
    }


def validate_layer2_optics(
    cpu_transmittance: dict[str, float],
    cycles_legacy: dict[str, Any] | None,
    cycles_native: dict[str, Any] | None,
    studio_parity_ok: bool | None,
    tol: dict[str, Any],
) -> dict[str, Any]:
    """Validate Layer 2 linear optical response against #62 CPU reference."""
    errors: list[str] = []
    max_cyc_err: float | None = None
    cyc_tol = float(tol["cycles_optics_v1_transmittance"])
    angle_keys = ("0", "60", "75")

    t0, t60, t75 = (float(cpu_transmittance[k]) for k in angle_keys)
    if not (1.0 >= t0 > t60 > t75 >= 0.0):
        errors.append(f"CPU transmittance out of range or not strictly decreasing: T0={t0:.5f}, T60={t60:.5f}, T75={t75:.5f}")

    details: dict[str, Any] = {}
    for col_name, col in (("legacy_glb", cycles_legacy), ("native_plugin", cycles_native)):
        if col is None:
            details[col_name] = {"status": "unverified"}
            continue
        if col.get("optics_colorspace") != "Non-Color":
            errors.append(
                f"{col_name} OpticsV1 colorspace is {col.get('optics_colorspace')!r}, expected 'Non-Color'"
            )
        t_map = col.get("transmittance_by_angle_deg") or {}
        col_errs: dict[str, float] = {}
        for k in angle_keys:
            if k not in t_map:
                errors.append(f"{col_name} missing transmittance at {k} deg")
                continue
            value = float(t_map[k])
            if not 0.0 <= value <= 1.0:
                errors.append(f"{col_name} invalid transmittance at {k} deg: {value}")
                continue
            err = abs(value - float(cpu_transmittance[k]))
            col_errs[k] = err
            max_cyc_err = err if max_cyc_err is None else max(max_cyc_err, err)
            if err > cyc_tol:
                errors.append(
                    f"{col_name} OpticsV1 {k} deg err {err:.5f} > {cyc_tol} "
                    f"(cycles={float(t_map[k]):.5f}, cpu={float(cpu_transmittance[k]):.5f})"
                )
        if all(k in t_map for k in angle_keys):
            if not (float(t_map["0"]) > float(t_map["60"]) > float(t_map["75"])):
                errors.append(f"{col_name} transmittance not strictly decreasing: {t_map}")
        details[col_name] = {
            "status": "verified" if not any(col_name in e for e in errors) else "failed",
            "abs_error_by_angle_deg": col_errs,
            "optics_colorspace": col.get("optics_colorspace"),
        }

    if studio_parity_ok is False:
        errors.append("Studio GPU optical_parity reported failure")

    return {
        "passed": len(errors) == 0,
        "errors": errors,
        "max_cycles_transmittance_err": max_cyc_err,
        "tolerance": cyc_tol,
        "columns": details,
        "studio_gpu_parity_status": (
            "unverified" if studio_parity_ok is None else ("verified" if studio_parity_ok else "failed")
        ),
    }


def validate_layer3_beauty(
    column_metrics: dict[str, list[dict[str, Any]]],
    camera_meta_by_col: dict[str, dict[str, Any]],
    scene_cfg: dict[str, Any],
    require_edge_darkening: bool = False,
) -> dict[str, Any]:
    """Validate Layer 3 beauty render alignment, camera FOV, and finite per-region metrics."""
    errors: list[str] = []
    expected_fov = float(scene_cfg["camera"]["vertical_fov_deg"])
    expected_res = [int(scene_cfg["camera"]["width"]), int(scene_cfg["camera"]["height"])]

    if set(column_metrics) != set(camera_meta_by_col):
        errors.append("beauty renderer readbacks and camera readbacks disagree")
    expected_eye = orbit_eye_m(scene_cfg["camera"])
    expected_direction = _vec_norm(_vec_sub(scene_cfg["camera"]["target_m"], expected_eye))
    for col_name, cam_meta in camera_meta_by_col.items():
        if _vec_max_abs_diff([float(cam_meta.get("vertical_fov_deg", -1.0))], [expected_fov], 1) > 0.1:
            errors.append(
                f"{col_name} vertical_fov_deg={cam_meta.get('vertical_fov_deg')} != {expected_fov}"
            )
        if list(cam_meta.get("resolution", [])) != expected_res:
            errors.append(f"{col_name} resolution={cam_meta.get('resolution')} != {expected_res}")

        for field, expected in (("eye_m", expected_eye), ("forward", expected_direction)):
            if _vec_max_abs_diff(cam_meta.get(field, []), expected, 3) > 1e-5:
                errors.append(f"{col_name} rendered camera {field} does not match the fixture")

    for col_name, regions in column_metrics.items():
        if len(regions) != len(LEG_REGIONS) or {r["label"] for r in regions} != set(LEG_REGIONS):
            errors.append(f"{col_name} must report all five unique leg regions")
        for reg in regions:
            if reg["label"] in ("ankle", "calf", "knee", "thigh") and reg["changed_pixel_count"] <= 0:
                errors.append(f"{col_name} region {reg['label']} has 0 changed pixels (bare==stocking?)")
            t_val = reg["sheerness"]["apparent_linear_transmittance"]
            e_ratio = reg["silhouette"]["edge_over_center_ratio"]
            fwhm = reg["highlight_width"]["fwhm_px"]
            if not (math.isfinite(t_val) and math.isfinite(e_ratio) and math.isfinite(fwhm)):
                errors.append(f"{col_name} region {reg['label']} contains non-finite metrics")
            if require_edge_darkening and reg["label"] == "calf" and e_ratio >= 1.0:
                errors.append(
                    f"{col_name} baseline calf edge_over_center_ratio={e_ratio:.4f} expected < 1.0"
                )

    return {"passed": len(errors) == 0, "errors": errors}


def _eval_opacity_v1_py(r: float, g: float, b: float, ndotv: float, beta: float, min_cos: float = 0.09) -> float:
    cos_v = max(abs(ndotv), min_cos)
    path = cos_v ** (-beta)
    t0 = min(1.0, max(0.0, g / max(r, 1e-6)))
    t = t0 ** path
    return min(1.0, max(0.0, b + r * (1.0 - t)))


def run_fault_injection_suite(snapshot: dict[str, Any]) -> list[dict[str, Any]]:
    """Run 4 deterministic deliberate fault-injection tests on copies of a valid snapshot."""
    results: list[dict[str, Any]] = []
    tol = snapshot["tolerances"]

    # Fault 1: Layer 1 denier & CRC32 drift
    leg_bad = copy.deepcopy(snapshot["legacy_l1"])
    nat_bad = copy.deepcopy(snapshot["native_l1"])
    nat_bad["denier"] = float(nat_bad.get("denier", 20.0)) + 20.0
    nat_bad["index_crc32"] = "00000000"
    nat_bad["samples"][0]["position_m"][0] += 0.005
    r1 = validate_layer1_parity(leg_bad, nat_bad, tol["contract_60"], snapshot["frozen"])
    results.append(
        {
            "id": "fault_layer1_denier_and_crc_drift",
            "layer": 1,
            "injected_fault": "denier +20D, index_crc32 corrupted, position_m +5mm",
            "triggered_failure": not r1["passed"],
            "errors": r1["errors"],
        }
    )

    # Fault 2: Layer 2 OpticsV1 misdecoded as sRGB instead of linear Non-Color
    calf_rgb8 = snapshot["calf_optics_rgb8"]
    beta = float(snapshot["fresnel_beta"])
    srgb_rgb = [srgb_to_linear(c / 255.0) for c in calf_rgb8]
    faulty_t_map = {
        k: 1.0 - _eval_opacity_v1_py(srgb_rgb[0], srgb_rgb[1], srgb_rgb[2], math.cos(math.radians(float(k))), beta)
        for k in ("0", "60", "75")
    }
    r2 = validate_layer2_optics(
        snapshot["cpu_transmittance"],
        None,
        {"transmittance_by_angle_deg": faulty_t_map, "optics_colorspace": "sRGB"},
        True,
        tol["optics_62_64"],
    )
    results.append(
        {
            "id": "fault_layer2_optics_v1_srgb_misdecode",
            "layer": 2,
            "injected_fault": "OpticsV1 decoded with sRGB EOTF instead of Non-Color linear",
            "triggered_failure": not r2["passed"],
            "errors": r2["errors"],
        }
    )

    # Fault 3: Layer 2 double attenuation (T * T)
    double_t_map = {k: float(v) * float(v) for k, v in snapshot["cpu_transmittance"].items()}
    r3 = validate_layer2_optics(
        snapshot["cpu_transmittance"],
        {"transmittance_by_angle_deg": double_t_map, "optics_colorspace": "Non-Color"},
        None,
        True,
        tol["optics_62_64"],
    )
    results.append(
        {
            "id": "fault_layer2_double_attenuation",
            "layer": 2,
            "injected_fault": "double-applied transmittance (T^2)",
            "triggered_failure": not r3["passed"],
            "errors": r3["errors"],
        }
    )

    # Fault 4: Layer 3 bare swapped for stocking (0 changed px) + mismatched FOV
    scene = snapshot["scene_cfg"]
    cfg = scene["camera"]
    eye = orbit_eye_m(cfg)
    valid_regions = [
        {
            "label": region,
            "changed_pixel_count": 10,
            "sheerness": {"apparent_linear_transmittance": 0.8},
            "silhouette": {"edge_over_center_ratio": 0.8},
            "highlight_width": {"fwhm_px": 4.0},
        }
        for region in LEG_REGIONS
    ]
    cam = {
        "vertical_fov_deg": cfg["vertical_fov_deg"],
        "resolution": [cfg["width"], cfg["height"]],
        "eye_m": eye,
        "forward": _vec_norm(_vec_sub(cfg["target_m"], eye)),
    }
    bad_regions = copy.deepcopy(valid_regions)
    next(row for row in bad_regions if row["label"] == "calf")["changed_pixel_count"] = 0
    swapped = validate_layer3_beauty({"col": bad_regions}, {"col": cam}, scene, require_edge_darkening=True)
    bad_cam = {"col": {**cam, "vertical_fov_deg": cfg["vertical_fov_deg"] + 15.0}}
    wrong_fov = validate_layer3_beauty({"col": valid_regions}, bad_cam, scene, require_edge_darkening=True)
    results.append(
        {
            "id": "fault_layer3_bare_swapped_and_fov_mismatch",
            "layer": 3,
            "injected_fault": "bare image swapped for stocking (0 changed px) & FOV 40°->55°",
            "triggered_failure": not swapped["passed"] and not wrong_fov["passed"],
            "errors": swapped["errors"] + wrong_fov["errors"],
        }
    )
    return results


# ---------------------------------------------------------------------------
# Host discovery, FFI CPU reference, image I/O, and CLI orchestration
# ---------------------------------------------------------------------------

def discover_target_dir() -> Path:
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return Path(json.loads(proc.stdout)["target_directory"])


def shared_lib_name() -> str:
    if sys.platform == "darwin":
        return "libreachin_ffi.dylib"
    if sys.platform == "win32":
        return "reachin_ffi.dll"
    return "libreachin_ffi.so"


def detect_blender(explicit: str | None) -> str | None:
    if explicit:
        return explicit if Path(explicit).is_file() else None
    found = shutil.which("blender")
    if found:
        return found
    mac_default = Path("/Applications/Blender.app/Contents/MacOS/Blender")
    if mac_default.is_file():
        return str(mac_default)
    return None


def get_version_line(cmd: list[str]) -> str:
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=15)
        out = (proc.stdout or proc.stderr or "").strip().splitlines()
        return out[0] if out else "unknown"
    except Exception as exc:
        return f"error: {exc}"


def source_receipt() -> tuple[str, str]:
    """Read the tracked source revision/state without refreshing the Git index."""
    try:
        head = run_cmd(["git", "rev-parse", "HEAD"]).stdout.strip()
        if len(head) != 40 or any(ch not in "0123456789abcdef" for ch in head):
            return "unknown", "unknown"
        state = run_cmd(["git", "--no-optional-locks", "status", "--porcelain=v1", "--untracked-files=no"]).stdout
        return head, "dirty" if state.strip() else "clean"
    except (OSError, subprocess.SubprocessError):
        return "unknown", "unknown"


def _load_abi_module():
    import importlib.util

    abi_path = REPO_ROOT / "plugins" / "blender" / "reachin_stockings" / "abi.py"
    spec = importlib.util.spec_from_file_location("reachin_stockings_abi_standalone", abi_path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)
    return mod


def cpu_optics_reference_ffi(
    lib_path: Path, calf_rgb8: list[int], fresnel_beta: float
) -> dict[str, Any]:
    """Query #62 CPU reference via reachin-ffi C ABI."""
    abi = _load_abi_module()

    lib, _, info = abi.load_library(str(lib_path))
    calf_lin = (calf_rgb8[0] / 255.0, calf_rgb8[1] / 255.0, calf_rgb8[2] / 255.0)
    t_map = {}
    for deg in (0.0, 60.0, 75.0):
        ndotv = math.cos(math.radians(deg))
        t_map[f"{int(deg)}"] = 1.0 - abi.eval_opacity_v1(lib, calf_lin, 0.0, ndotv, fresnel_beta)

    view_tbn = (-0.5, 0.0, math.sqrt(0.75))
    light_tbn = (0.5, 0.0, math.sqrt(0.75))
    fil_low = abi.sample_filament_from_v1(lib, tuple(calf_rgb8), 1.54, 0.435, 0.048, 0.0, view_tbn, light_tbn)
    fil_high = abi.sample_filament_from_v1(lib, tuple(calf_rgb8), 1.54, 0.25, 0.048, 0.0, view_tbn, light_tbn)
    return {
        "core_abi": info,
        "transmittance_by_angle_deg": t_map,
        "filament_sample_low_gloss": fil_low,
        "filament_sample_high_gloss": fil_high,
    }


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


def run_cmd(cmd: list[str], env: dict[str, str] | None = None, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(cmd, cwd=REPO_ROOT, env=env, capture_output=True, text=True, check=check)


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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--samples", choices=("black_sheer_baseline", "all"), default="all")
    parser.add_argument("--cycles-samples", type=int, default=24)
    parser.add_argument("--blender", default=None)
    blender_mode = parser.add_mutually_exclusive_group()
    blender_mode.add_argument("--skip-blender", action="store_true")
    blender_mode.add_argument("--require-blender", action="store_true")
    gpu_mode = parser.add_mutually_exclusive_group()
    gpu_mode.add_argument("--skip-gpu", action="store_true")
    gpu_mode.add_argument("--require-gpu", action="store_true")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--skip-legacy-tests", action="store_true")
    parser.add_argument("--skip-live-blender-fault", action="store_true")
    args = parser.parse_args()

    # Require an unused directory. Never recursively delete old results or unrelated files.
    out_dir = args.out.absolute()
    out_dir.mkdir(parents=True, exist_ok=False)

    scene_cfg = json.loads(SCENE_JSON.read_text(encoding="utf-8"))
    expected_60 = json.loads((ASSET_V1_FIXTURE / "expected.json").read_text(encoding="utf-8"))

    start_commit, start_tracked_state = source_receipt()
    target_dir = discover_target_dir()
    release_dir = target_dir / "release"
    if not args.skip_build:
        run_cmd(["cargo", "build", "--locked", "--release", "-p", "reachin-cli", "-p", "reachin-ffi"])
        run_cmd(
            [
                "cargo",
                "build",
                "--locked",
                "--release",
                "-p",
                "reachin-gpu",
                "--example",
                "optical_parity",
                "--example",
                "optical_diagnostic",
            ]
        )

    cli_bin = release_dir / ("reachin-cli.exe" if sys.platform == "win32" else "reachin-cli")
    lib_path = release_dir / shared_lib_name()
    parity_bin = release_dir / "examples" / ("optical_parity.exe" if sys.platform == "win32" else "optical_parity")
    diag_bin = release_dir / "examples" / ("optical_diagnostic.exe" if sys.platform == "win32" else "optical_diagnostic")

    blender_bin = None if args.skip_blender else detect_blender(args.blender)
    if args.require_blender and not blender_bin:
        raise RuntimeError("Blender required (--require-blender) but not found")
    blender_version = get_version_line([blender_bin, "--version"]) if blender_bin else "unverified (not found/skipped)"

    # Studio GPU parity check (#64)
    gpu_status = "unverified"
    gpu_adapter_str = "unverified"
    studio_parity_ok: bool | None = None
    parity_out = out_dir / "optical-parity"
    if args.skip_gpu:
        run_cmd([str(parity_bin), "--cpu-only", "--out", str(parity_out)])
    else:
        p_cmd = [str(parity_bin), "--out", str(parity_out)]
        if args.require_gpu:
            p_cmd.append("--require-gpu")
        proc = run_cmd(p_cmd, check=False)
        if proc.returncode != 0:
            raise RuntimeError(f"optical_parity failed:\n{proc.stdout}\n{proc.stderr}")
        p_report = json.loads((parity_out / "parity_report.json").read_text(encoding="utf-8"))
        adapter = p_report.get("adapter")
        if p_report.get("schema") != "reachin.studio-optical-parity.v1":
            raise RuntimeError("unrecognized Studio GPU parity report schema")
        if p_report.get("gpu_status") == "passed" and adapter and p_report.get("gpu_deviations"):
            hardware = adapter.get("hardware", adapter.get("device_type") in ("IntegratedGpu", "DiscreteGpu")) is True
            if args.require_gpu and not hardware:
                raise RuntimeError(f"Hardware GPU required, but optical_parity used {adapter}")
            gpu_status = "verified" if hardware else "software_or_unknown"
            gpu_adapter_str = f"{adapter.get('name')} ({adapter.get('backend')})"
            studio_parity_ok = True
        else:
            if args.require_gpu or p_report.get("gpu_status") != "skipped_no_adapter":
                raise RuntimeError(f"Studio GPU parity did not complete: {p_report.get('gpu_status')!r}")
            gpu_status = "unverified"

    # Compute fixed 3D-projected ROIs once for all samples
    cam_cfg = scene_cfg["camera"]
    w = int(cam_cfg["width"])
    h = int(cam_cfg["height"])
    rois = compute_projected_leg_rois(expected_60["samples"], cam_cfg, w, h)

    # Read Core ABI metadata
    abi = _load_abi_module()

    _, _, abi_info = abi.load_library(str(lib_path))

    env_meta = {
        "git_commit": start_commit,
        "git_tracked_state": start_tracked_state,
        "binary_source": "reused_unverified" if args.skip_build else "cargo_build_this_run",
        "platform": platform.platform(),
        "rustc_version": get_version_line(["rustc", "--version"]),
        "blender_version": blender_version,
        "blender_status": "verified" if blender_bin else "unverified",
        "gpu_status": gpu_status,
        "gpu_adapter": gpu_adapter_str,
        "core_abi": f"v{abi_info['abi_version']} (core {abi_info['core_version']})",
    }

    selected_samples = scene_cfg["samples"]
    if args.samples == "black_sheer_baseline":
        selected_samples = [s for s in selected_samples if s["id"] == "black_sheer_baseline"]

    sample_reports: list[dict[str, Any]] = []
    baseline_fault_snapshot: dict[str, Any] | None = None
    extra_checks: dict[str, Any] = {}

    for s_cfg in selected_samples:
        sid = s_cfg["id"]
        recipe_path = REPO_ROOT / s_cfg["recipe_path"]
        recipe = json.loads(recipe_path.read_text(encoding="utf-8"))
        s_dir = out_dir / sid
        s_dir.mkdir(parents=True, exist_ok=True)
        pkg_dir = s_dir / "pkg"

        # Export engineering package (without --display-scene so #60 recipe stays exact)
        run_cmd(
            [
                str(cli_bin),
                "export",
                "--recipe",
                str(recipe_path),
                "--out",
                str(pkg_dir),
                "--optics-v1",
            ]
        )

        # Layer 1 #60 contract check on black baseline
        pkg_contract_ok = None
        if s_cfg["is_baseline"]:
            run_cmd([sys.executable, "-m", "uv", "run", str(REPO_ROOT / "tools" / "asset_contract.py"), "--package", str(pkg_dir)]
                    if shutil.which("uv") is None
                    else ["uv", "run", str(REPO_ROOT / "tools" / "asset_contract.py"), "--package", str(pkg_dir)])
            pkg_contract_ok = True

        # Legacy Blender regression checks & DISPLAY_SCENE seated replay check on baseline
        if s_cfg["is_baseline"] and blender_bin and not args.skip_legacy_tests:
            with tempfile.TemporaryDirectory() as bt:
                b_env = {**os.environ, "BLENDER_USER_RESOURCES": bt}
                run_cmd(
                    [
                        blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                        "--python", str(REPO_ROOT / "tools" / "test_blender_import_fit.py"),
                        "--", str(pkg_dir), str(BUNDLED_OBJ),
                    ],
                    env=b_env,
                )
                run_cmd(
                    [
                        blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                        "--python", str(REPO_ROOT / "tools" / "test_blender_micro_normal.py"),
                        "--", str(pkg_dir),
                    ],
                    env=b_env,
                )
                seated_recipe = copy.deepcopy(recipe)
                seated_recipe["pose"]["preset"] = "seated"
                seated_recipe["pose"]["animate_walk"] = False
                seated_path = s_dir / "seated_display.rsk.json"
                seated_path.write_text(json.dumps(seated_recipe, indent=2) + "\n", encoding="utf-8")
                seated_pkg = s_dir / "pkg_seated"
                run_cmd(
                    [
                        str(cli_bin), "export", "--recipe", str(seated_path),
                        "--out", str(seated_pkg), "--display-scene", "--optics-v1",
                    ]
                )
                run_cmd(
                    [
                        blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                        "--python", str(REPO_ROOT / "tools" / "check_display_scene_blender.py"),
                        "--", str(seated_pkg),
                    ],
                    env=b_env,
                )
                extra_checks = {
                    "legacy_import_fit": "passed",
                    "legacy_micro_normal": "passed",
                    "display_scene_seated_replay": "passed",
                }

        # Prepare a_pose recipe copy for Layer 3 Studio capture so pose matches bind pose
        diag_recipe = copy.deepcopy(recipe)
        diag_recipe["pose"]["preset"] = "a_pose"
        diag_recipe["pose"]["knee_bend"] = 0.0
        diag_recipe["pose"]["hip_shift"] = 0.0
        diag_recipe["pose"]["heel_arch"] = 0.0
        diag_recipe["pose"]["animate_walk"] = False
        diag_recipe_path = s_dir / "a_pose.rsk.json"
        diag_recipe_path.write_text(json.dumps(diag_recipe, indent=2) + "\n", encoding="utf-8")

        # Run Blender worker (Columns 1 & 2)
        b_worker_res: dict[str, Any] | None = None
        if blender_bin:
            b_out = s_dir / "blender"
            with tempfile.TemporaryDirectory() as bt:
                b_env = {**os.environ, "BLENDER_USER_RESOURCES": bt}
                cmd = [
                    blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                    "--python", str(REPO_ROOT / "tools" / "blender_compare_worker.py"),
                    "--",
                    "--recipe", str(recipe_path),
                    "--pkg", str(pkg_dir),
                    "--lib", str(lib_path),
                    "--scene", str(SCENE_JSON),
                    "--out", str(b_out),
                    "--sample-id", sid,
                    "--samples", str(args.cycles_samples),
                ]
                if s_cfg["is_baseline"]:
                    cmd.append("--is-baseline")
                run_cmd(cmd, env=b_env)
            b_worker_res = json.loads((b_out / "blender_worker_result.json").read_text(encoding="utf-8"))
            if (b_worker_res.get("schema") != "reachin.blender-compare-worker.v1"
                    or b_worker_res.get("sample_id") != sid or b_worker_res.get("fault_srgb_optics") is not False):
                raise RuntimeError(f"Unexpected Blender worker report for {sid}")

        # Run Studio optical_diagnostic (Column 3)
        studio_out = s_dir / "studio"
        studio_pair_info: dict[str, Any] | None = None
        studio_camera: dict[str, Any] | None = None
        if studio_parity_ok is True:
            cap_cfg = {
                "width": w,
                "height": h,
                "camera": {
                    "target_m": cam_cfg["target_m"],
                    "yaw_rad": cam_cfg["yaw_rad"],
                    "pitch_rad": cam_cfg["pitch_rad"],
                    "distance_m": cam_cfg["distance_m"],
                },
                "lighting": [scene_cfg["lighting"]["preset"]],
                "regions": [
                    {"label": r["label"], "x": r["x"], "y": r["y"], "width": r["width"], "height": r["height"]}
                    for r in rois
                ],
            }
            cap_path = s_dir / "capture.json"
            cap_path.write_text(json.dumps(cap_cfg, indent=2) + "\n", encoding="utf-8")
            run_cmd([str(diag_bin), str(diag_recipe_path), str(cap_path), str(studio_out)])
            studio_manifest = json.loads((studio_out / "optical-diagnostic.json").read_text(encoding="utf-8"))
            capture = studio_manifest["capture"]
            eye = orbit_eye_m(capture["camera"])
            studio_camera = {
                "vertical_fov_deg": studio_manifest["output"]["fov_y_deg"],
                "resolution": [capture["width"], capture["height"]],
                "eye_m": eye,
                "forward": _vec_norm(_vec_sub(capture["camera"]["target_m"], eye)),
                "source": "Studio diagnostic manifest: requested orbit and declared renderer FOV (not measured camera matrix)",
            }
            matching_adapter = all(studio_manifest["adapter"].get(k) == adapter.get(k) for k in ("name", "backend"))
            if (studio_manifest.get("schema") != "reachin.optical-diagnostic.v1"
                    or not matching_adapter or len(studio_manifest["pairs"]) != 1
                    or studio_manifest["pairs"][0]["lighting"] != scene_cfg["lighting"]["preset"]):
                raise RuntimeError("Studio diagnostic report does not match the requested lighting")
            studio_pair_info = studio_manifest["pairs"][0]

        # Read calf OpticsV1 RGB8 + Fresnel beta from exported package manifest/OpticsV1
        pkg_manifest = json.loads((pkg_dir / "manifest.json").read_text(encoding="utf-8"))
        fresnel_beta = float(pkg_manifest["optics"]["fresnel_beta"])
        from PIL import Image

        calf_corner = next(s for s in expected_60["samples"] if s["region"] == "calf" and s["side"] == "negative_x")
        calf_px = calf_corner["pixel"]
        with Image.open(pkg_dir / "textures" / "OpticsV1.png") as oi:
            calf_rgb8 = list(oi.getpixel((calf_px[0], calf_px[1])))

        # Layer 1 validation
        if b_worker_res is not None:
            leg_l1 = b_worker_res["legacy_glb"]["layer1"]
            nat_l1 = b_worker_res["native_plugin"]["layer1"]
            l1_res = validate_layer1_parity(
                leg_l1, nat_l1, scene_cfg["tolerances"]["contract_60"],
                expected_60 if s_cfg["is_baseline"] else None,
            )
            l1_res["status"] = "verified" if l1_res["passed"] else "failed"
            l1_res["package_asset_contract_60"] = pkg_contract_ok
        else:
            l1_res = {
                "status": "unverified",
                "passed": True,
                "errors": [],
                "package_asset_contract_60": pkg_contract_ok,
            }

        # Layer 2 validation
        cpu_ref = cpu_optics_reference_ffi(lib_path, calf_rgb8, fresnel_beta)
        cyc_leg_l2 = b_worker_res["legacy_glb"]["layer2"] if b_worker_res else None
        cyc_nat_l2 = b_worker_res["native_plugin"]["layer2"] if b_worker_res else None
        l2_res = validate_layer2_optics(
            cpu_ref["transmittance_by_angle_deg"],
            cyc_leg_l2,
            cyc_nat_l2,
            studio_parity_ok,
            scene_cfg["tolerances"]["optics_62_64"],
        )
        l2_res["cpu_transmittance_by_angle_deg"] = cpu_ref["transmittance_by_angle_deg"]
        l2_res["calf_optics_rgb8"] = calf_rgb8
        l2_res["fresnel_beta"] = fresnel_beta
        if cyc_leg_l2:
            l2_res["columns"]["legacy_glb"]["transmittance_by_angle_deg"] = cyc_leg_l2["transmittance_by_angle_deg"]
            l2_res["columns"]["legacy_glb"]["specular_coupon_linear_luma"] = cyc_leg_l2["specular_coupon_linear_luma"]
        if cyc_nat_l2:
            l2_res["columns"]["native_plugin"]["transmittance_by_angle_deg"] = cyc_nat_l2["transmittance_by_angle_deg"]
            l2_res["columns"]["native_plugin"]["specular_coupon_linear_luma"] = cyc_nat_l2["specular_coupon_linear_luma"]
        l2_res["status"] = evidence_status(
            l2_res["passed"], 2 * (b_worker_res is not None) + (studio_parity_ok is True), 3
        )
        l2_res["studio_scope"] = "Independent #64 fixture/sweep; not this sample's rendered material"
        for col_name, col in (("legacy_glb", cyc_leg_l2), ("native_plugin", cyc_nat_l2)):
            if col is not None and (
                not _vec_max_abs_diff([col["fresnel_beta"]], [fresnel_beta], 1) <= 1e-6
                or not _vec_max_abs_diff([col["min_cosine"]], [0.09], 1) <= 1e-6
                or col["calf_pixel"] != calf_px
            ):
                l2_res["errors"].append(f"{col_name}: optical coupon metadata differs from the package input")
        if l2_res["errors"]:
            l2_res["passed"] = False
            l2_res["status"] = "failed"

        # Layer 3 per-region metrics
        regions_by_col: dict[str, list[dict[str, Any]]] = {}
        cam_meta_by_col: dict[str, dict[str, Any]] = {}
        col_pngs: list[tuple[str, Path | None, str]] = []

        if b_worker_res is not None:
            for col_name, title in (("legacy_glb", "1. Legacy GLB (Cycles AgX)"), ("native_plugin", "2. Native Plugin (Cycles AgX)")):
                bare_p = s_dir / "blender" / b_worker_res[col_name]["layer3"]["bare_png"]
                stock_p = s_dir / "blender" / b_worker_res[col_name]["layer3"]["stocking_png"]
                bare_bytes, bw, bh = load_rgb_bytes(bare_p)
                stock_bytes, sw, sh = load_rgb_bytes(stock_p)
                if (bw, bh) != (w, h) or (sw, sh) != (w, h):
                    raise RuntimeError(f"{col_name}: render dimensions differ from the fixture")
                regions_by_col[col_name] = [analyze_leg_region_rgb(bare_bytes, stock_bytes, w, h, r) for r in rois]
                cam_meta_by_col[col_name] = b_worker_res[col_name]["layer3"]["camera"]
                col_pngs.append((title, stock_p, "UNVERIFIED"))
        else:
            col_pngs.append(("1. Legacy GLB (Cycles AgX)", None, "UNVERIFIED (Blender skipped/missing)"))
            col_pngs.append(("2. Native Plugin (Cycles AgX)", None, "UNVERIFIED (Blender skipped/missing)"))

        if studio_pair_info is not None:
            bare_p = studio_out / studio_pair_info["bare_png"]
            stock_p = studio_out / studio_pair_info["stocking_png"]
            bare_bytes, bw, bh = load_rgb_bytes(bare_p)
            stock_bytes, sw, sh = load_rgb_bytes(stock_p)
            if (bw, bh) != (w, h) or (sw, sh) != (w, h):
                raise RuntimeError("Studio render dimensions differ from the fixture")
            regions_by_col["studio_gpu"] = [analyze_leg_region_rgb(bare_bytes, stock_bytes, w, h, r) for r in rois]
            cam_meta_by_col["studio_gpu"] = studio_camera
            col_pngs.append(("3. Studio GPU (PBR Neutral)", stock_p, "UNVERIFIED"))
        else:
            col_pngs.append(("3. Studio GPU (PBR Neutral)", None, "UNVERIFIED (GPU skipped/missing)"))

        l3_res = validate_layer3_beauty(
            regions_by_col,
            cam_meta_by_col,
            scene_cfg,
            require_edge_darkening=bool(s_cfg["require_edge_darkening"]),
        )
        l3_res["regions_by_column"] = regions_by_col
        l3_res["rois"] = rois
        l3_res["camera_by_column"] = cam_meta_by_col
        l3_res["status"] = evidence_status(l3_res["passed"], len(regions_by_col), 3)

        # Generate 3-column contact sheet PNGs
        sheet_plain = s_dir / "3col_comparison.png"
        sheet_rois = s_dir / "3col_comparison_rois.png"
        write_3col_contact_sheet(col_pngs, rois, w, h, sheet_plain, sheet_rois)

        sample_reports.append(
            {
                "id": sid,
                "label": s_cfg["label"],
                "is_baseline": bool(s_cfg["is_baseline"]),
                "recipe_path": s_cfg["recipe_path"],
                "layer1": l1_res,
                "layer2": l2_res,
                "layer3": l3_res,
                "contact_sheet_png": str(sheet_plain.relative_to(out_dir)),
                "contact_sheet_rois_png": str(sheet_rois.relative_to(out_dir)),
                "unmeasured_items": s_cfg["unmeasured_items"],
            }
        )

        if not all(layer["passed"] for layer in (l1_res, l2_res, l3_res)):
            raise RuntimeError(
                f"{sid} failed.\n"
                f"L1={l1_res['errors']}\nL2={l2_res['errors']}\nL3={l3_res['errors']}"
            )
        if s_cfg["is_baseline"]:
            if b_worker_res is not None:
                baseline_fault_snapshot = {
                    "tolerances": scene_cfg["tolerances"],
                    "frozen": expected_60,
                    "legacy_l1": b_worker_res["legacy_glb"]["layer1"],
                    "native_l1": b_worker_res["native_plugin"]["layer1"],
                    "calf_optics_rgb8": calf_rgb8,
                    "fresnel_beta": fresnel_beta,
                    "cpu_transmittance": cpu_ref["transmittance_by_angle_deg"],
                    "scene_cfg": scene_cfg,
                }

    # Fault injection suite
    if baseline_fault_snapshot is None:
        baseline_fault_snapshot = {
            "tolerances": scene_cfg["tolerances"],
            "frozen": expected_60,
            "legacy_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": expected_60["index_crc32"],
                "resolution": expected_60["resolution"],
                "denier": 20.0,
                "samples": expected_60["samples"],
                "wiring": dict.fromkeys(REQUIRED_WIRING, True),
            },
            "native_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": expected_60["index_crc32"],
                "resolution": expected_60["resolution"],
                "denier": 20.0,
                "samples": expected_60["samples"],
                "material": {"base_alpha_mode": "CHANNEL_PACKED"},
                "wiring": dict.fromkeys(REQUIRED_WIRING, True),
            },
            "calf_optics_rgb8": [121, 66, 0],
            "fresnel_beta": 0.45,
            "cpu_transmittance": sample_reports[0]["layer2"]["cpu_transmittance_by_angle_deg"],
            "scene_cfg": scene_cfg,
        }

    fault_checks = run_fault_injection_suite(baseline_fault_snapshot)

    # Live Blender Cycles sRGB OpticsV1 fault check
    if blender_bin and not args.skip_live_blender_fault:
        f_out = out_dir / "fault-live-srgb-optics"
        b_cfg = scene_cfg["samples"][0]
        with tempfile.TemporaryDirectory() as bt:
            b_env = {**os.environ, "BLENDER_USER_RESOURCES": bt}
            run_cmd(
                [
                    blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                    "--python", str(REPO_ROOT / "tools" / "blender_compare_worker.py"),
                    "--",
                    "--recipe", str(REPO_ROOT / b_cfg["recipe_path"]),
                    "--pkg", str(out_dir / b_cfg["id"] / "pkg"),
                    "--lib", str(lib_path),
                    "--scene", str(SCENE_JSON),
                    "--out", str(f_out),
                    "--sample-id", b_cfg["id"],
                    "--samples", "8",
                    "--fault-srgb-optics",
                ],
                env=b_env,
            )
        f_res = json.loads((f_out / "blender_worker_result.json").read_text(encoding="utf-8"))
        if (f_res.get("schema") != "reachin.blender-compare-worker.v1"
                or f_res.get("sample_id") != b_cfg["id"] or f_res.get("fault_srgb_optics") is not True):
            raise RuntimeError("Unexpected Blender live fault report")
        f_l2 = validate_layer2_optics(
            baseline_fault_snapshot["cpu_transmittance"],
            None,
            f_res["native_plugin"]["layer2"],
            True,
            scene_cfg["tolerances"]["optics_62_64"],
        )
        measured_err = f_l2["max_cycles_transmittance_err"]
        numeric_fault = measured_err is not None and measured_err > f_l2["tolerance"]
        fault_checks.append(
            {
                "id": "fault_live_cycles_optics_v1_srgb",
                "layer": 2,
                "injected_fault": "live Blender Cycles OpticsV1 image colorspace flipped to sRGB",
                "triggered_failure": not f_l2["passed"] and numeric_fault,
                "errors": f_l2["errors"],
            }
        )

    all_faults_triggered = all(fc["triggered_failure"] for fc in fault_checks)
    if not all_faults_triggered:
        raise RuntimeError(f"Some fault injection checks did NOT trigger failure: {fault_checks}")

    end_commit, end_tracked_state = source_receipt()
    source_unchanged = (
        start_tracked_state == end_tracked_state == "clean" and start_commit == end_commit
    )
    env_meta["source_matches_start"] = source_unchanged
    env_meta["git_commit_after"] = end_commit
    env_meta["git_tracked_state_after"] = end_tracked_state
    env_meta["sample_scope"] = args.samples
    full_evidence = full_comparison_verified(
        blender_present=blender_bin is not None,
        gpu_status=gpu_status,
        fresh_build=not args.skip_build,
        clean_unchanged_source=source_unchanged,
        all_samples=args.samples == "all",
        legacy_checks=not args.skip_legacy_tests,
        live_fault=not args.skip_live_blender_fault,
    )
    report = {
        "schema": "reachin.blender-studio-comparison.v1",
        "status": "verified" if full_evidence else "partial",
        "version": 1,
        "environment": env_meta,
        "scene": scene_cfg,
        "extra_checks": extra_checks,
        "samples": sample_reports,
        "fault_injection_checks": fault_checks,
    }
    (out_dir / "comparison_report.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n", encoding="utf-8"
    )
    (out_dir / "comparison_report.md").write_text(
        format_markdown_report(report), encoding="utf-8"
    )
    print(
        f"COMPARE_BLENDER_STUDIO_{'OK' if full_evidence else 'PARTIAL'} samples={len(sample_reports)} "
        f"blender={env_meta['blender_status']} gpu={env_meta['gpu_status']} "
        f"faults={len(fault_checks)}/{len(fault_checks)} out={out_dir}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
