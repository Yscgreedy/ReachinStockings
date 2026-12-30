"""Pure-Python color, camera projection, ROI, and region metrics helpers.

Must remain importable with Python stdlib only for CI unit tests.
"""

from __future__ import annotations

import math
import statistics
from typing import Any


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
