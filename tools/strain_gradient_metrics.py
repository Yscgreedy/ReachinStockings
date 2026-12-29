"""Numerical readers for the native full-leg strain/optics acceptance scene."""

import numpy as np

# Coordinates on the neutral Standard reference, not auto-fit anatomy landmarks.
REGIONS_M = {
    "thigh": (0.600, 0.655),
    "knee": (0.435, 0.495),
    "calf": (0.250, 0.345),
    "ankle": (0.115, 0.155),
    "instep": (0.067, 0.126),
}
BANDS = {"front": (0.80, 1.0), "middle": (0.55, 0.80), "rim": (0.12, 0.55)}
MIN_PIXELS = 18
SKIN_MIN_LUMA = 0.002
ABSOLUTE_VISIBILITY_LIMIT = 0.03
INTERVENTION_LIMIT = 0.004


def region_id(neutral_point):
    _, y, z = neutral_point
    lo, hi = REGIONS_M["instep"]
    if lo <= z < hi and y < -0.072:
        return 5
    for i, (name, (lo, hi)) in enumerate(REGIONS_M.items(), 1):
        if name != "instep" and lo <= z < hi:
            return i
    return 0


def face_metrics(positions, uv, metre_scale):
    """Columns [lambda_u, lambda_v, area, cosine_shear], one row per face."""
    positions, uv = np.asarray(positions, np.float64), np.asarray(uv, np.float64)
    if (positions.ndim != 3 or positions.shape[1:] != (3, 3)
            or uv.shape != (len(positions), 3, 2) or not len(positions)
            or not np.isfinite(positions).all() or not np.isfinite(uv).all()
            or np.shape(metre_scale) != (2,) or not np.isfinite(metre_scale).all()
            or np.min(metre_scale) <= 0):
        raise ValueError("invalid triangle stream or relaxed reference")
    a, b = np.moveaxis((uv[:, 1:] - uv[:, :1]) * metre_scale, 1, 0)
    ex, ey = np.moveaxis(positions[:, 1:] - positions[:, :1], 1, 0)
    det = a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0]
    if np.any(abs(det) <= 1e-6 * np.linalg.norm(a, axis=1) * np.linalg.norm(b, axis=1)):
        raise ValueError("degenerate UV triangle in registered chart")
    u = (ex * b[:, 1, None] - ey * a[:, 1, None]) / det[:, None]
    v = (ey * a[:, 0, None] - ex * b[:, 0, None]) / det[:, None]
    hoop, axial = np.linalg.norm(u, axis=1), np.linalg.norm(v, axis=1)
    area = np.linalg.norm(np.cross(u, v), axis=1)
    if np.any(np.minimum(hoop, axial) < 1e-5) or np.any(area <= 1e-5 * hoop * axial):
        raise ValueError("degenerate evaluated triangle in registered chart")
    return np.column_stack((hoop, axial, area, np.einsum("ij,ij->i", u, v) / (hoop * axial)))


def relative_metrics(neutral, posed):
    ratios = posed[:, :3] / neutral[:, :3]
    return np.column_stack((ratios, posed[:, 3] - neutral[:, 3]))


def sample_repeat_u_clamp_v(image, uv):
    """Bilinear sample a Blender bottom-left-origin linear data image."""
    image, uv = np.asarray(image), np.asarray(uv)
    if (image.ndim != 3 or min(image.shape) < 1 or uv.ndim != 2
            or uv.shape[1] != 2 or not np.isfinite(uv).all()):
        raise ValueError("invalid texture or UV array")
    h, w, _ = image.shape
    x = np.mod(uv[:, 0], 1.0) * w - 0.5
    y = np.clip(uv[:, 1] * h - 0.5, 0.0, h - 1)
    i, j = np.floor(x).astype(int), np.floor(y).astype(int)
    tx, ty = (x - i)[:, None], (y - j)[:, None]
    lo = image[j, i % w] * (1 - tx) + image[j, (i + 1) % w] * tx
    j2 = np.minimum(j + 1, h - 1)
    hi = image[j2, i % w] * (1 - tx) + image[j2, (i + 1) % w] * tx
    return lo * (1 - ty) + hi * ty


def direct_visibility(optics, baked_alpha, abs_ndotv, beta, min_cos):
    """Independent first-hit Optics V1 camera-visibility calculation.

    Returns 1 - opacity and invalid/legacy fallback mask. This is not a
    measured total transmission, BRDF or contact response.
    """
    optics, baked_alpha, abs_ndotv = map(np.asarray, (optics, baked_alpha, abs_ndotv))
    if (optics.ndim != 2 or optics.shape[1] != 3 or
            baked_alpha.shape != (len(optics),) or abs_ndotv.shape != (len(optics),)
            or not all(np.isfinite(t).all() for t in (optics, baked_alpha, abs_ndotv))
            or np.min(optics, initial=0) < 0 or np.max(optics, initial=0) > 1
            or np.min(baked_alpha, initial=0) < 0 or np.max(baked_alpha, initial=0) > 1
            or np.min(abs_ndotv, initial=0) < 0 or np.max(abs_ndotv, initial=0) > 1
            or not np.isfinite([beta, min_cos]).all() or not 0 < min_cos <= 1):
        raise ValueError("invalid Optics V1 readback")
    r, g, b = optics.T
    invalid = (g > r) | (r + b > 1 + 4 * 2 ** -23) | (beta < 0)
    t0 = np.clip(g / np.maximum(r, 1e-6), 0, 1)
    path = np.maximum(abs_ndotv, min_cos) ** -max(beta, 0)
    opacity = np.clip(b + r * (1 - t0 ** path), 0, 1)
    return 1 - np.where(invalid, baked_alpha, opacity), invalid


def roi_masks(regions, paired, mu, min_pixels=MIN_PIXELS, required_regions=tuple(REGIONS_M)):
    """Require all 15 regions/view cohorts, not just aggregate coverage."""
    if regions.shape != paired.shape or regions.shape != mu.shape:
        raise ValueError("ROI arrays differ in shape")
    if (not required_regions or len(set(required_regions)) != len(required_regions)
            or not set(required_regions) <= set(REGIONS_M)):
        raise ValueError("invalid requested region coverage")
    for index, name in enumerate(REGIONS_M, 1):
        if name not in required_regions:
            continue
        for band, (lo, hi) in BANDS.items():
            valid = paired & (regions == index) & (mu >= lo) & ((mu <= hi) if hi == 1 else (mu < hi))
            n = int(np.count_nonzero(valid))
            if n < min_pixels:
                raise ValueError(f"undersampled {name}/{band}: {n} < {min_pixels}")
            yield name, band, valid


def summary(values):
    a = np.asarray(values)
    if not len(a) or not np.isfinite(a).all():
        raise ValueError("empty or nonfinite observation")
    return {
        "mean": a.mean(axis=0, dtype=np.float64).tolist(),
        "p10": np.quantile(a, 0.10, axis=0).tolist(),
        "median": np.median(a, axis=0).tolist(),
        "p90": np.quantile(a, 0.90, axis=0).tolist(),
    }



def independent_seeds(first, second):
    """Detect aliased stochastic captures before comparing effect sizes."""
    a, b = map(np.asarray, (first, second))
    if (a.shape != b.shape or a.ndim != 2 or a.shape[1] != 3 or len(a) < MIN_PIXELS
            or not np.isfinite(a).all() or not np.isfinite(b).all()):
        raise ValueError("invalid or undersampled independent seed captures")
    delta = np.max(np.abs(a - b), axis=1)
    count = int(np.count_nonzero(delta > 1e-5))
    if count < max(8, len(delta) * 0.05):
        raise ValueError("independent Cycles seeds have duplicated or nearly identical readback")
    return {"count": count, "pixels": len(delta), "mean_abs_rgb_max": float(delta.mean()),
            "max_abs_rgb": float(delta.max())}
