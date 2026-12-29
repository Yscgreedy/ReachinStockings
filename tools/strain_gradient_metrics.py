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


CLOSURE_PROTOCOL = "reachin-c-closure.v2"
CLOSURE_STATES = ("legacy", "refreshed")


def closure_capture_identity(source_chart_sha, recipe_sha, binding_sha, receipt, camera, measurement_mask):
    """Digest of shared geometry/pose/camera and measured pixel registration."""
    import hashlib
    import json

    mask = np.asarray(measurement_mask)
    if mask.ndim != 2 or mask.dtype != np.bool_:
        raise ValueError("invalid closure identity mask")
    payload = [source_chart_sha, recipe_sha, binding_sha, receipt, camera,
               hashlib.sha256(np.ascontiguousarray(mask).tobytes()).hexdigest()]
    return hashlib.sha256(json.dumps(payload, sort_keys=True, separators=(",", ":"),
                                     allow_nan=False).encode()).hexdigest()


def closure_frame_note(identity, view, seed, stage, state, backing):
    """Exact role embedded by Blender in native EXR Note metadata (not pixels)."""
    if (len(identity) != 64 or any(c not in "0123456789abcdef" for c in identity)
            or view not in ("whole_leg", "instep") or type(seed) is not int
            or stage not in ("direct", "isolated_alpha", "restored")
            or state not in ("bare", *CLOSURE_STATES) or backing not in ("black", "white")):
        raise ValueError("invalid closure frame identity")
    return "|".join((CLOSURE_PROTOCOL, identity, view, str(seed), stage, state, backing))


def closure_exr_note(path):
    """Read a bounded single-image EXR header, including the native Note field."""
    import struct

    def zstring(file):
        value = bytearray()
        while len(value) <= 255:
            char = file.read(1)
            if char == b"\x00":
                return bytes(value)
            if not char:
                break
            value += char
        raise ValueError("malformed EXR role metadata")

    with open(path, "rb") as file:
        if file.read(4) != b"\x76\x2f\x31\x01":
            raise ValueError("not an OpenEXR file")
        raw_version = file.read(4)
        if len(raw_version) != 4 or struct.unpack("<I", raw_version)[0] & 0x1000:
            raise ValueError("multipart or malformed EXR role metadata")
        note = None
        while file.tell() < 1024 * 1024:
            name = zstring(file)
            if not name:
                if note is None:
                    raise ValueError("missing EXR closure Note")
                return note
            kind = zstring(file)
            length = file.read(4)
            if len(length) != 4 or (length := struct.unpack("<I", length)[0]) > 1024 * 1024:
                raise ValueError("oversized EXR role metadata")
            value = file.read(length)
            if len(value) != length:
                raise ValueError("truncated EXR role metadata")
            if name == b"Note":
                if kind != b"string" or note is not None:
                    raise ValueError("invalid EXR closure Note")
                note = value.decode("utf-8", errors="strict")
        raise ValueError("oversized EXR header")


def closure_measurements(analytic, full, isolated):
    """Two-seed RGB engineering controls, not physical total transmission.

    The only absolute tolerance applies to the isolated pore control vs the
    analytic first-hit estimate. Full Principled excess is reported, never
    treated as a causal decomposition or forced to equal the direct estimate.
    """
    if set(analytic) != set(full) or set(analytic) != set(isolated) or set(analytic) != set(CLOSURE_STATES):
        raise ValueError("missing closure state")
    result = {}
    for state in CLOSURE_STATES:
        model, complete, pore = (np.asarray(source[state], np.float64) for source in (analytic, full, isolated))
        if (model.ndim != 1 or len(model) < MIN_PIXELS or complete.shape != (2, len(model), 3)
                or pore.shape != complete.shape or not all(np.isfinite(a).all() for a in (model, complete, pore))
                or np.any((model < 0) | (model > 1)) or np.any((pore < -1e-6) | (pore > 1 + 1e-6))):
            raise ValueError("malformed closure capture")
        bias = (pore - model[None, :, None]).mean(axis=1)
        residual = complete - pore
        max_bias = float(np.abs(bias).max())
        result[state] = {
            "analytic_first_hit": summary(model),
            "isolated_alpha_gain_rgb": [summary(x) for x in pore],
            "full_camera_gain_rgb": [summary(x) for x in complete],
            "isolated_minus_analytic_mean_rgb": bias.tolist(),
            "isolated_absolute_max_abs_mean_bias": max_bias,
            "isolated_status": "within_engineering_tolerance" if max_bias <= ABSOLUTE_VISIBILITY_LIMIT else "unresolved",
            "full_minus_isolated_rgb": [summary(x) for x in residual],
        }
    expected = float(np.mean(np.asarray(analytic["refreshed"], np.float64) - analytic["legacy"]))
    delta = np.asarray(isolated["refreshed"], np.float64) - isolated["legacy"]
    mean = delta.mean(axis=1)
    error = float(np.abs(mean - expected).max())
    return {"states": result, "analytic_material_delta": expected,
            "isolated_material_delta_rgb": [summary(x) for x in delta],
            "isolated_material_delta_max_abs_mean_error": error,
            "isolated_material_delta_status": "within_engineering_tolerance" if error <= INTERVENTION_LIMIT else "unresolved"}


def isolated_gradient_proof(rows):
    """Require resolved isolated-pore response across distinct anatomy.

    The full camera signal is separately checked for sensitivity, never signs
    or agreement with the first-hit model. Small unresolved cohorts remain in
    the report and cannot contribute to this resolution gate.
    """
    regions = set()
    strongest = [0.0, 0.0]
    resolved_cohorts = []
    for row in rows:
        closure = row["closure_isolation"]
        expected = closure["analytic_material_delta"]
        mean0, mean1 = (np.asarray(q["mean"], np.float64) for q in closure["isolated_material_delta_rgb"])
        observed = (float(mean0.mean()), float(mean1.mean()))
        if (closure["isolated_material_delta_status"] == "within_engineering_tolerance"
                and min(map(abs, observed)) >= 0.003 and observed[0] * observed[1] > 0
                and expected * observed[0] > 0 and abs(observed[0] - observed[1]) < 0.002):
            regions.add(row["region"])
            resolved_cohorts.append(row["region"] + "/" + row["view"])
        strongest = [max(a, abs(float(q[0]))) for a, q in zip(strongest, (mean0, mean1), strict=True)]
    if len(regions) < 2 or min(strongest) <= 0.009:
        raise ValueError("no resolved isolated Alpha transfer gradient across distinct regions and independent seeds")
    return {"resolved_regions": sorted(regions), "resolved_cohorts": sorted(resolved_cohorts),
            "max_abs_first_rgb_mean_per_seed": strongest}
