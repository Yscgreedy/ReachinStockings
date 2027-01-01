"""Pose-aligned cross-leg highlight observations for scene-linear Blender QA."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass
import math

import numpy as np

LANDMARKS = ("thigh", "knee", "calf", "ankle", "instep")
LUMA = np.array((0.2126, 0.7152, 0.0722), dtype=np.float64)
SCHEMA = "reachin.transverse-highlight-profiles.v1"


@dataclass(frozen=True)
class LegTrack:
    mask_id: int
    # Anatomical order; x/y are zero-based pixel centers, origin lower left.
    anchors_px: tuple[tuple[float, float], ...]


@dataclass(frozen=True)
class ProfileSettings:
    longitudinal_step_px: float = 3.0
    min_width_px: int = 12
    max_half_span_px: int = 256
    min_peak_luma: float = 0.002
    snr_multiple: float = 3.0
    max_center_step_fraction: float = 0.12


def _runs(mask):
    indices = np.flatnonzero(np.diff(np.r_[False, mask, False]))
    return list(zip(indices[::2], indices[1::2]))


def _as_rgb(frame, shape):
    frame = np.asarray(frame, dtype=np.float64)
    if frame.shape != (*shape, 3) or not np.isfinite(frame).all():
        raise ValueError("Expected finite, matching scene-linear Rec.709 RGB frames")
    return frame @ LUMA


def _cross_sections(track, shape, step):
    pts = np.asarray(track.anchors_px, dtype=np.float64)
    h, w = shape
    if (pts.shape not in {(len(LANDMARKS), 2), (len(LANDMARKS)-1, 2)}
            or not np.isfinite(pts).all() or (pts < 0).any() or (pts[:, 0] >= w).any()
            or (pts[:, 1] >= h).any()):
        raise ValueError("Expected five in-bounds lower-left pixel-center landmarks, or four if instep is unobserved")
    arc = np.r_[0.0, np.cumsum(np.linalg.norm(np.diff(pts, axis=0), axis=1))]
    if (np.diff(arc) < 2).any():
        raise ValueError("Adjacent landmarks must be separated by at least two pixels")
    n = int(math.ceil(arc[-1] / step))
    if n > 8192:
        raise ValueError("Longitudinal sample budget exceeded")
    station = np.unique(np.r_[np.linspace(0, arc[-1], n + 1), arc])

    def interp(s):
        return np.stack([np.interp(s, arc, pts[:, i]) for i in range(2)], axis=-1)

    centers = interp(station)
    # A symmetric secant smooths the tangent at authored anchor joins, not the signal.
    tangent = interp(station + 4) - interp(station - 4)
    norms = np.linalg.norm(tangent, axis=1)
    if (norms < 1e-6).any():
        raise ValueError("Track reverses locally; author a non-degenerate centerline")
    normal = np.stack((-tangent[:, 1], tangent[:, 0]), axis=-1) / norms[:, None]
    return zip(station, centers, normal), {float(s): name for s, name in zip(arc, LANDMARKS)}


def _sample_cross_section(array, ids, side, points):
    # Bilinear reads are valid only if every contributing pixel belongs to this leg.
    xy = np.floor(points).astype(np.int64)
    x, y = xy.T
    h, w = ids.shape
    valid = (x >= 0) & (y >= 0) & (x + 1 < w) & (y + 1 < h)
    x, y = np.clip(x, 0, w - 2), np.clip(y, 0, h - 2)
    fx, fy = (points - xy).T
    v = np.zeros(len(points))
    for dx, dy, weight in ((0, 0, (1-fx)*(1-fy)), (1, 0, fx*(1-fy)),
                           (0, 1, (1-fx)*fy), (1, 1, fx*fy)):
        valid &= (weight <= 1e-10) | (ids[y+dy, x+dx] == side)
        v += weight * array[y+dy, x+dx]
    return v, valid


def _smooth(values):
    return np.convolve(np.pad(values, 1, mode="edge"), (0.25, 0.5, 0.25), mode="valid")


def characterize_band(values, repeat=None, *, min_peak_luma=0.002, snr_multiple=3.0):
    """Characterize one contiguous valid profile, one sample per projected pixel."""
    vals = np.asarray(values, dtype=np.float64)
    if vals.ndim != 1 or len(vals) < 8 or not np.isfinite(vals).all():
        raise ValueError("A profile requires at least eight finite samples")
    n = len(vals)
    edge = max(2, n // 8)
    x = np.arange(n, dtype=np.float64)
    smooth = _smooth(vals)
    left_shoulder, right_shoulder = np.median(smooth[:edge]), np.median(smooth[-edge:])
    shoulder_center = 0.5*(edge-1)
    slope = (right_shoulder-left_shoulder)/(n-1-2*shoulder_center)
    baseline = left_shoulder+slope*(x-shoulder_center)
    detrended = smooth-baseline
    peak = float(detrended.max())
    noise = None
    if repeat is not None:
        replicate = np.asarray(repeat, dtype=np.float64)
        if replicate.shape != vals.shape or not np.isfinite(replicate).all():
            raise ValueError("Repeat profile shape or samples invalid")
        # Difference across independent replicate pairs; not a variance estimator
        # for the physical reflector. Keep a conservative unsmoothed p90 floor.
        noise = float(np.quantile(abs(vals-replicate), 0.90))
    result = {"peak_luma_over_baseline": peak, "repeat_abs_difference_p90": noise}
    details = {"raw_luma": vals.tolist(), "detrended_luma": detrended.tolist(),
               "baseline_luma": baseline.tolist()}
    if peak < min_peak_luma:
        return result | {"status": "no_peak"}, details
    if noise is not None and peak < snr_multiple*noise:
        return result | {"status": "low_snr"}, details
    threshold = 0.5*peak
    spans = _runs(detrended >= threshold)
    result["half_height_bands"] = len(spans)
    if len(spans) != 1:
        return result | {"status": "multiple"}, details
    lo, hi = spans[0]
    if lo == 0 or hi == n or detrended[0] >= threshold or detrended[-1] >= threshold:
        return result | {"status": "clipped"}, details

    def crossing(i, j):
        return float(i+(j-i)*(threshold-detrended[i])/(detrended[j]-detrended[i]))

    # Resolve equal-valued contiguous maxima at the center, without jumping to an edge.
    maxima = np.flatnonzero(np.isclose(detrended, peak, rtol=1e-10, atol=1e-12))
    peak_x = float(maxima.mean())
    fwhm = crossing(hi-1, hi)-crossing(lo-1, lo)
    return result | {"status": "single", "peak_sample": peak_x, "fwhm_px": fwhm}, details


def _place_band(band, start, width):
    if band["status"] == "single":
        peak = band.pop("peak_sample")
        band["peak_offset_px"] = float(start + peak)
        band["peak_x_fraction"] = peak / (width - 1)
        band["fwhm_over_leg_width"] = band["fwhm_px"] / width
    return band


def _repeat_agreement(rows, step_gate):
    # P90 can miss a narrow band entirely. Require agreement across seeds
    # at each station AND continuity along each of the two independent traces.
    counts = Counter()
    breaks = []
    previous = None
    current = longest = 0.0
    for row in rows:
        repeat = row.get("repeat_band")
        if repeat is None:
            reason = row["status"]  # shared geometry exclusion
        elif row["status"] != "single" or repeat["status"] != "single":
            reason = "not_both_single"
        elif abs(row["peak_x_fraction"] - repeat["peak_x_fraction"]) > step_gate:
            reason = "seed_center_disagreement"
        else:
            reason = "agreed"
        counts[reason] += 1
        arc = row["arc_px"]
        if reason != "agreed":
            breaks.append({"arc_px": arc, "kind": reason})
            previous = None
            current = 0.0
            continue
        if previous is not None:
            jumped = [name for name, a, b in (
                ("primary", previous, row), ("repeat", previous["repeat_band"], repeat)
            ) if abs(a["peak_x_fraction"] - b["peak_x_fraction"]) > step_gate]
            if jumped:
                breaks.append({"arc_px": arc, "kind": "center_jump", "traces": jumped})
                current = 0.0
            else:
                current += arc - previous["arc_px"]
                longest = max(longest, current)
        previous = row
    length = rows[-1]["arc_px"] - rows[0]["arc_px"]
    return {"counts": dict(sorted(counts.items())), "breaks": breaks,
            "longest_unbroken_arc_px": longest,
            "longest_unbroken_track_fraction": longest / length if length > 0 else None}


def _continuity(rows, step_gate):
    status_counts = dict(sorted(Counter(r["status"] for r in rows).items()))
    visible = [r for r in rows if r["status"] not in {
        "occluded", "outside_frame", "insufficient_width", "disconnected_support",
    }]
    single = status_counts.get("single", 0)
    breaks = []
    current = 0.0
    longest = 0.0
    for a, b in zip(rows, rows[1:]):
        if a["status"] != "single" or b["status"] != "single":
            if a["status"] != b["status"]:
                breaks.append({"arc_px": b["arc_px"], "kind": b["status"],
                               "previous": a["status"]})
            current = 0.0
            continue
        if abs(a["peak_x_fraction"]-b["peak_x_fraction"]) > step_gate:
            breaks.append({"arc_px": b["arc_px"], "kind": "center_jump"})
            current = 0.0
            continue
        current += b["arc_px"]-a["arc_px"]
        longest = max(longest, current)
    length = rows[-1]["arc_px"]-rows[0]["arc_px"]
    return {"counts": status_counts, "visible_row_count": len(visible),
            "single_of_visible_fraction": single/len(visible) if visible else None,
            "longest_unbroken_arc_px": longest,
            "longest_unbroken_track_fraction": longest/length if length > 0 else None,
            "breaks": breaks}


def measure_leg_profiles(
    signal_rgb, first_hit_ids, tracks, *, spec_off_rgb=None, repeat_rgb=None,
    repeat_spec_off_rgb=None, bare_rgb=None, side_support=None,
    settings=ProfileSettings(), direct_glossy_pass=False,
):
    """Take paired signed differences or explicitly descriptive combined RGB.

    side_support optionally maps each leg ID to its unobstructed projection mask.
    Input frames must already be checked for camera/geometry/lighting/seed parity
    by the capture caller. Bare RGB is never substituted for the specular control.
    """
    ids = np.asarray(first_hit_ids)
    if ids.ndim != 2 or min(ids.shape) < 2 or ids.size > 16_777_216 or ids.dtype.kind not in "iu":
        raise ValueError("Expected a bounded integer first-hit image")
    if not (0.5 <= settings.longitudinal_step_px <= 32
            and 8 <= settings.min_width_px <= settings.max_half_span_px <= 1024
            and math.isfinite(settings.min_peak_luma) and settings.min_peak_luma > 0
            and math.isfinite(settings.snr_multiple) and settings.snr_multiple > 0
            and 0 < settings.max_center_step_fraction < 1):
        raise ValueError("Invalid profile settings")
    if not tracks or len(tracks) > 2 or len(set(t.mask_id for t in tracks.values())) != len(tracks):
        raise ValueError("Expected one or two different leg IDs")
    if any(type(t.mask_id) is not int or not 1 <= t.mask_id <= 255 for t in tracks.values()):
        raise ValueError("Leg mask IDs must be positive integers")
    measured = _as_rgb(signal_rgb, ids.shape)
    bare = _as_rgb(bare_rgb, ids.shape) if bare_rgb is not None else None
    paired = spec_off_rgb is not None
    if paired and direct_glossy_pass:
        raise ValueError("Do not conflate a Cycles pass with a material intervention")
    if paired:
        measured -= _as_rgb(spec_off_rgb, ids.shape)
    if (repeat_spec_off_rgb is not None) != (paired and repeat_rgb is not None):
        raise ValueError("Paired repeats require both frames and cannot mix signal routes")
    repeat = _as_rgb(repeat_rgb, ids.shape) if repeat_rgb is not None else None
    if repeat_spec_off_rgb is not None:
        repeat -= _as_rgb(repeat_spec_off_rgb, ids.shape)

    report = {"schema": SCHEMA, "signal_kind": "matched_specular_intervention" if paired
              else "cycles_glossy_direct_times_color" if direct_glossy_pass
              else "combined_descriptive_proxy",
              "encoding": "scene_linear_rec709", "coordinate_origin": "lower_left_pixel_center",
              "has_independent_repeat": repeat is not None, "has_bare_control": bare is not None,
              "has_isolated_side_projection": side_support is not None,
              "image_size_px": [ids.shape[1], ids.shape[0]], "parameters": vars(settings),
              "tracks": {}}
    radii = np.arange(-settings.max_half_span_px, settings.max_half_span_px+1)
    for name, track in tracks.items():
        side = track.mask_id
        measured_rows = []
        sections, landmarks = _cross_sections(track, ids.shape, settings.longitudinal_step_px)
        support = None
        if side_support is not None:
            support = np.asarray(side_support[side])
            if support.shape != ids.shape or support.dtype.kind != "b":
                raise ValueError("Side projection must be a matching boolean mask")
        for s, center, axis in sections:
            points = center[None, :] + radii[:, None]*axis
            signal, valid = _sample_cross_section(measured, ids, side, points)
            if support is None:
                full = valid
            else:
                _, full = _sample_cross_section(measured, support, True, points)
            row = {"arc_px": float(s), "center_px": center.tolist(), "transverse_axis": axis.tolist(),
                   "landmark": landmarks.get(float(s))}
            measured_rows.append(row)
            middle = settings.max_half_span_px
            candidates = [(a, b) for a,b in _runs(full) if a <= middle < b]
            if not candidates:
                row["status"] = "occluded" if full.any() else "insufficient_width"
                continue
            lo, hi = candidates[0]
            width = int(hi-lo)
            row["leg_width_px"] = width
            row["visible_fraction"] = float(valid[lo:hi].mean())
            if row["visible_fraction"] < 1.0:
                row["status"] = "occluded"
                continue
            if lo == 0 or hi == len(points) or np.any(points[lo:hi, :] < 1) or (
                    points[lo:hi, :] >= (ids.shape[1]-2, ids.shape[0]-2)).any():
                row["status"] = "outside_frame"
                continue
            if width < settings.min_width_px:
                row["status"] = "insufficient_width"
                continue
            if support is None and len(_runs(valid)) > 1:
                row["status"] = "disconnected_support"
                continue
            replicate = None if repeat is None else _sample_cross_section(repeat, ids, side, points)[0][lo:hi]
            observation, profiles = characterize_band(signal[lo:hi], replicate,
                    min_peak_luma=settings.min_peak_luma, snr_multiple=settings.snr_multiple)
            row.update(_place_band(observation, radii[lo], width))
            if replicate is not None:
                other, _ = characterize_band(
                    replicate, signal[lo:hi], min_peak_luma=settings.min_peak_luma,
                    snr_multiple=settings.snr_multiple)
                row["repeat_band"] = _place_band(other, radii[lo], width)
                if row["status"] == other["status"] == "single":
                    row["seed_peak_delta_px"] = other["peak_offset_px"] - row["peak_offset_px"]
                    row["seed_fwhm_delta_px"] = other["fwhm_px"] - row["fwhm_px"]
            if row["landmark"]:
                row.update(profiles)
                if bare is not None:
                    row["bare_combined_luma"] = _sample_cross_section(bare, ids, side, points)[0][lo:hi].tolist()
        report["tracks"][name] = {"mask_id": side, "anchors_px": track.anchors_px, "sections": measured_rows,
                                  "unobserved_landmarks": list(LANDMARKS[len(track.anchors_px):]),
                                  "continuity": _continuity(measured_rows, settings.max_center_step_fraction)}
        if repeat is not None:
            report["tracks"][name]["repeat_agreement"] = _repeat_agreement(
                measured_rows, settings.max_center_step_fraction)
    return report
