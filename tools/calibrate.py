# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5", "h5py==3.16.0", "scipy==1.18.1"]
# ///
"""Offline measurement checks. No network or writes to the recipe database."""

import argparse
import csv
import hashlib
import json
import re
import subprocess
from pathlib import Path

import h5py
import numpy as np
from scipy.optimize import nnls

ROOT = Path(__file__).resolve().parents[1]
# Fingerprints identify the cited Zenodo revision. No observations are embedded.
FILES = {
    "clamped_force_data.txt": "7cd7ac0b92a9f22b568c4bf90aa59386862c7cf4eac78e45aed96830592734bf",
    "clamped_picture_info.txt": "ee8279f07c85b93ff79cd49bd133925729936dfb9a6a545daee03b4c90d287a5",
    "clamped_stitch_posx.h5": "8a6f61770bcd58c746cf89a39e73e791b43b9adef924e2510c0eae98a82cd6b4",
    "clamped_stitch_posy.h5": "7b3d0736e5afe497ebffdaaa585cca3eb9b8cd1edf92729ffca138d652d520bb",
    "Read me.txt": "75e0b3e0916924c8ce578b347592ced53a8c39a8244232ff0841a51df90a92b9",
    "sliding_force_data.txt": "8ff6d6980d5229558f0aea3df78b6c20b28e0828ff5677266960b42fa5f8d4d1",
}


def sha256_file(path):
    with path.open("rb") as fp:
        return hashlib.file_digest(fp, "sha256").hexdigest()


def check_source(folder):
    for name, expected in FILES.items():
        if sha256_file(folder / name) != expected:
            raise ValueError(f"Wrong version or incomplete file: {name}")


def cycles(length):
    """Identify peaks and intervening minima using a Schmitt trigger."""
    lo, hi = np.quantile(length, [0.15, 0.85])
    peaks, starts = [], [0]
    rising = True
    for i, x in enumerate(length):
        if rising and x >= hi:
            if peaks:
                a = peaks[-1]
                starts.append(a + int(np.argmin(length[a:i])))
            rising = False
        elif not rising and x <= lo:
            a = starts[-1]
            peaks.append(a + int(np.argmax(length[a:i])))
            rising = True
    if not rising or len(peaks) != 5 or len(starts) != len(peaks):
        raise ValueError("Expected five complete cycles")
    return list(zip(starts, peaks, starts[1:] + [len(length) - 1]))


def errors(predicted, observed):
    residual = predicted - observed
    return {
        "mae_N": float(np.mean(abs(residual))),
        "rmse_N": float(np.sqrt(np.mean(residual**2))),
        "max_abs_N": float(np.max(abs(residual))),
    }


def fit_tension(length, force, start, low, high, left, right):
    """Nonnegative spring bundle. Only displacement history enters the state."""
    knots = np.array([0, 0.1, 0.2, 0.3, 0.4, 0.6, 0.7, 0.8, 0.85, 0.9, 0.95, 0.975, 0.99])
    slack, gain = np.meshgrid(low + (high - low) * knots, [1.0, 0.8, 0.5, 0.25, 0.1, 0.04])
    slack, gain = slack.ravel(), gain.ravel()
    # A spring can slip at its extension-dependent limit, but never push.
    basis = np.empty((len(length), len(slack)))
    state = np.maximum(length[0] - slack, 0) * gain
    previous = length[0]
    for i, x in enumerate(length):
        cap = gain * np.maximum(x - slack, 0)
        state = np.minimum(np.maximum(state + (x - previous), 0), cap)
        basis[i] = state
        previous = x
    train = (np.arange(len(length)) < start) & ((length <= left) | (length >= right))

    def solve(mask):
        coefficients, _ = nnls(basis[train][:, mask], force[train])
        return coefficients, basis[:, mask] @ coefficients

    _, elastic = solve(gain == 1)
    weights, predicted = solve(np.ones_like(gain, dtype=bool))
    springs = [
        {"slack_mm": float(s), "gain": float(g), "stiffness_n_per_mm": float(k)}
        for s, g, k in zip(slack, gain, weights)
        if k > 0
    ]
    return springs, elastic, predicted


def replay(springs, length, expected):
    payload = json.dumps({"springs": springs, "length_mm": length.tolist()}, allow_nan=False)
    result = subprocess.run(
        [
            "cargo",
            "run",
            "--locked",
            "--quiet",
            "--release",
            "-p",
            "reachin-core",
            "--example",
            "tension_probe",
        ],
        cwd=ROOT,
        input=payload,
        text=True,
        stdout=subprocess.PIPE,
        check=True,
    )
    actual = np.array(json.loads(result.stdout))
    np.testing.assert_allclose(actual, expected, atol=1e-9, rtol=0)
    return float(np.max(abs(actual - expected)))


def force_test(data, *, replay_csv=None):
    time, length, force = data.T
    if not np.isfinite(data).all() or (np.diff(time) < 0).any():
        raise ValueError("Invalid time series")
    segments = cycles(length)
    # Common domain and spacing derived from training only.
    train = segments[:-1]
    low = max(max(length[a], length[b]) for a, _, b in train)
    high = min(length[p] for _, p, _ in train)
    grid = np.linspace(low, high, 201)
    left, right = low + 0.4 * (high - low), low + 0.6 * (high - low)
    keep = (grid <= left) | (grid >= right)

    def branch(a, b):
        x, y = length[a : b + 1], force[a : b + 1]
        # Exclude raw observations before resampling so interpolation at
        # either endpoint cannot peek into the held-out extension interval.
        mask = (x <= left) | (x >= right)
        x, y = x[mask], y[mask]
        unique, index, n = np.unique(x, return_inverse=True, return_counts=True)
        return np.interp(grid, unique, np.bincount(index, weights=y) / n)

    curves = np.array([[branch(a, p), branch(p, b)] for a, p, b in train])
    mean = curves.mean(axis=0)
    std = curves.std(axis=0, ddof=1)
    baseline = mean.mean(axis=0)
    a, p, b = segments[-1]
    springs, elastic, tension = fit_tension(length, force, a, low, high, left, right)
    model = {
        "model": "uniaxial_sliding_springs_v1",
        "springs": springs,
        "initial_height_mm": float(length[0]),
        "cycle5_elastic_mae_N": errors(elastic[a:], force[a:])["mae_N"],
        "domain_mm": [float(low), float(high)],
        "cycle5_mae_N": errors(tension[a:], force[a:])["mae_N"],
        "cycle5_work_mJ": float(np.trapezoid(tension[a:], length[a:])),
    }
    if replay_csv is not None:
        np.savetxt(
            replay_csv,
            np.column_stack(
                [
                    time[a:],
                    length[a:],
                    force[a:],
                    elastic[a:],
                    tension[a:],
                    (length[a:] > left) & (length[a:] < right),
                ]
            ),
            delimiter=",",
            comments="",
            header="time_s,length_mm,measured_N,elastic_N,history_N,holdout",
        )
        model["rust_max_abs_error_N"] = replay(springs, length, tension)
    metrics = {}
    for direction, (name, start, end) in enumerate([("load", a, p), ("unload", p, b)]):
        x = length[start : end + 1]
        y = force[start : end + 1]
        sel = (x > left) & (x < right)
        if not sel.any():
            raise ValueError("Empty holdout")

        metrics[name] = {
            "n": int(sel.sum()),
            "elastic": errors(elastic[start : end + 1][sel], y[sel]),
            "history": errors(tension[start : end + 1][sel], y[sel]),
            "pooled": errors(np.interp(x[sel], grid[keep], baseline[keep]), y[sel]),
            "directional": errors(np.interp(x[sel], grid[keep], mean[direction, keep]), y[sel]),
        }
    result = {
        "tension_model": model,
        "samples": len(data),
        "training_cycles": [1, 2, 3, 4],
        "test_cycle": 5,
        "test_length_mm": [float(left), float(right)],
        "metrics": metrics,
        "max_training_repeat_sd_N": float(std[:, keep].max()),
        "cycles": [
            {
                "time_s": [float(time[a]), float(time[b])],
                "max_force_N": float(force[a : b + 1].max()),
                "loop_work_mJ": float(np.trapezoid(force[a : b + 1], length[a : b + 1])),
            }
            for a, _, b in segments
        ],
    }
    mean[:, ~keep] = np.nan
    std[:, ~keep] = np.nan
    return result, np.column_stack([grid, grid / grid[0], mean.T, std.T, keep])


def strain_test(folder, out):
    # Read reference pitches from the author's local documentation.
    notes = (folder / "Read me.txt").read_text(encoding="utf-8")
    dx, dy = [float(re.search(k + r"\*=\s*([0-9.]+)\s*mm", notes)[1]) for k in ("c", "w")]
    frames = np.loadtxt(folder / "clamped_picture_info.txt", skiprows=1)
    axes = []
    for axis in ("x", "y"):
        with h5py.File(folder / f"clamped_stitch_pos{axis}.h5") as f:
            axes.append(f["dataset"][:])
    # MATLAB dimensions are reversed in these HDF5 files.
    xy = np.stack(axes, axis=-1)
    if xy.shape != (150, 36, 43, 2) or not np.isfinite(xy).all():
        raise ValueError("Invalid stitch grid")
    if not np.array_equal(frames[:, 0], np.arange(1, len(xy) + 1)):
        raise ValueError("Frame index mismatch")
    u, v = np.diff(xy, axis=1) / dx, np.diff(xy, axis=2) / dy
    # Two triangles per cell. At the opposite corner both edges reverse.
    f = np.stack(
        [
            np.concatenate([u[:, :, :-1], v[:, :-1]], axis=-1),
            np.concatenate([u[:, :, 1:], v[:, 1:]], axis=-1),
        ],
        axis=1,
    )
    matrices = f.reshape(*f.shape[:-1], 2, 2)
    gram = matrices @ matrices.swapaxes(-1, -2)
    lengths = np.sqrt(gram.diagonal(axis1=-2, axis2=-1))
    shear = gram[..., 0, 1] / lengths.prod(axis=-1)
    det = np.linalg.det(matrices)
    expected = np.concatenate([lengths, shear[..., None], abs(det[..., None])], axis=-1)
    result = subprocess.run(
        [
            "cargo",
            "run",
            "--locked",
            "--release",
            "--quiet",
            "-p",
            "reachin-geometry",
            "--example",
            "strain_probe",
        ],
        cwd=ROOT,
        input=f.astype("<f4").tobytes(),
        stdout=subprocess.PIPE,
        check=True,
    )
    actual = np.frombuffer(result.stdout, dtype="<f4").reshape(expected.shape)
    error = np.max(abs(actual - expected), axis=(0, 1, 2, 3))
    if not np.all(error < 1e-5):
        raise ValueError(f"Strain mismatch: {error}")
    summary = np.median(actual, axis=(1, 2, 3))
    np.savetxt(
        out / "strain.csv",
        np.column_stack([frames, summary]),
        delimiter=",",
        header="frame,time_s,height_mm,median_hoop,median_axial,median_shear,median_area",
        comments="",
    )
    return {
        "frames": len(frames),
        "triangles": det.size,
        "nonpositive_det": int((det <= 0).sum()),
        "max_abs_error_vs_float64": dict(zip(["hoop", "axial", "shear", "area"], error.tolist())),
        "reference": "author reference grid, projected 2D",
        "validation": "kinematics only",
    }


def zenodo(folder, out):
    check_source(folder)
    report = {
        "source": "https://doi.org/10.5281/zenodo.17075127",
        "credit": "Samuel Poincloux",
        "license": "CC BY 4.0",
        "files_sha256": FILES,
        "material": "stockinette",
        "sample_id": "poincloux-17075127",
        "yarn_spec": None,
        "device": None,
        "orientation": "vertical loading",
        "conditioning": None,
        "instrument_uncertainty": None,
        "status": "experimental benchmark, not a calibrated hosiery recipe",
    }
    for name in ("clamped", "sliding"):
        data = np.loadtxt(folder / f"{name}_force_data.txt", skiprows=1)
        report[name], curves = force_test(data, replay_csv=out / f"{name}_cycle5.csv")
        report[name]["sample_id"] = f"poincloux-17075127-{name}"
        np.savetxt(
            out / f"{name}.csv",
            curves,
            delimiter=",",
            comments="",
            header="length_mm,ratio_to_training_low,load_N,unload_N,load_sd_N,unload_sd_N,fit_node",
        )
    report["clamped"]["strain"] = strain_test(folder, out)
    return report


def luminance(path):
    a = np.load(path, allow_pickle=False)
    if a.dtype.kind != "f" or not np.isfinite(a).all() or (a < 0).any() or a.size == 0:
        raise ValueError(f"Expected finite nonnegative floating point radiance: {path}")
    if a.ndim == 3 and a.shape[-1] == 3:
        return a @ np.array([0.2126, 0.7152, 0.0722])
    if a.ndim != 2:
        raise ValueError(f"Expected HxW or HxWx3: {path}")
    return a.astype(float)


def optics(folder, out):
    def read_image(name):
        path = (folder / name).resolve()
        if not path.is_relative_to(folder.resolve()):
            raise ValueError("Images must be inside the sample folder")
        return luminance(path)

    meta = json.loads((folder / "sample.json").read_text(encoding="utf-8"))
    for key in (
        "sample_id",
        "source",
        "license",
        "orientation",
        "device",
        "conditioning",
        "instrument_uncertainty",
        "yarn_spec",
        "kind",
    ):
        if key not in meta:
            raise ValueError(f"Missing metadata: {key}")
    if meta["kind"] not in ("synthetic", "measured"):
        raise ValueError("Specify synthetic or measured")
    rows = []
    with (folder / "angles.csv").open(encoding="utf-8-sig", newline="") as f:
        for row in csv.DictReader(f):
            angle = float(row["angle_deg"])
            if not np.isfinite(angle):
                raise ValueError("Invalid angle")
            fabric, blank = [read_image(row[k]) for k in ("fabric", "blank")]
            if fabric.shape != blank.shape or blank.mean() <= 0:
                raise ValueError("Check registration and blank exposure")
            delta = fabric - blank
            item = {
                "angle_deg": angle,
                "transmission": float(fabric.mean() / blank.mean()),
                "delta_mean": float(delta.mean()),
                "delta_sd": float(delta.std()),
                "delta_p05_p50_p95": np.percentile(delta, [5, 50, 95]).tolist(),
            }
            if row.get("reflection"):
                y = read_image(row["reflection"])
                item["reflected_p99"] = float(np.percentile(y, 99))
                item["reflected_mean"] = float(y.mean())
            rows.append(item)
    if not rows:
        raise ValueError("Empty angle series")
    rows.sort(key=lambda row: row["angle_deg"])
    return {"sample": meta, "observations": rows}


# Specimen dimensions from Sperl et al. (SIGGRAPH 2022), Section 4.3 / Fig. 4.
YLF_GAUGE_MM = 100.0
YLF_WIDTH_MM = 60.0
YLF_MAX_SLACK_RATIO = 2.95


def _load_stretch_csv(path):
    """Load YarnLevelFabrics elongation,force,tag CSV in acquisition order."""
    elongation, force, tags = [], [], []
    with path.open(encoding="utf-8-sig", newline="") as fp:
        for row in csv.DictReader(fp):
            e = float(row["elongation"])
            f = float(row["force"])
            t = row["tag"].strip().lower()
            if t not in ("loading", "unloading"):
                raise ValueError(f"Unexpected tag {t!r} in {path}")
            elongation.append(e)
            force.append(f)
            tags.append(t)
    elong = np.asarray(elongation, dtype=float)
    forces = np.asarray(force, dtype=float)
    if elong.size < 6 or not np.isfinite(elong).all() or not np.isfinite(forces).all():
        raise ValueError(f"Invalid stretch curve: {path}")
    return elong, forces, np.asarray(tags)


def fit_tension_single_cycle(length, force, low, high, left, right):
    """Fit nonnegative sliding-spring bundle on a single loading/unloading cycle.

    Forces inside the open holdout interval (left, right) never enter nnls,
    while displacement state advances continuously across the ordered sequence.
    """
    knots = np.array([0.0, 0.1, 0.2, 0.3, 0.4, 0.6, 0.7, 0.8, 0.85, 0.9, 0.95, 0.975, 0.99])
    max_slack = min(high, YLF_GAUGE_MM * YLF_MAX_SLACK_RATIO - 1e-6)
    min_slack = max(low, YLF_GAUGE_MM)
    slack_vals = np.clip(min_slack + (max(max_slack, min_slack) - min_slack) * knots, YLF_GAUGE_MM, YLF_GAUGE_MM * YLF_MAX_SLACK_RATIO - 1e-6)
    slack, gain = np.meshgrid(slack_vals, [1.0, 0.8, 0.5, 0.25, 0.1, 0.04])
    slack, gain = slack.ravel(), gain.ravel()

    basis = np.empty((len(length), len(slack)))
    state = np.maximum(length[0] - slack, 0.0) * gain
    previous = length[0]
    for i, x in enumerate(length):
        cap = gain * np.maximum(x - slack, 0.0)
        state = np.minimum(np.maximum(state + (x - previous), 0.0), cap)
        basis[i] = state
        previous = x

    train = (length <= left) | (length >= right)
    if not train.any():
        raise ValueError("Empty training set after excluding holdout interval")

    def solve(mask):
        coefficients, _ = nnls(basis[train][:, mask], force[train])
        return coefficients, basis[:, mask] @ coefficients

    _, elastic = solve(gain == 1.0)
    weights, predicted = solve(np.ones_like(gain, dtype=bool))
    springs = [
        {"slack_mm": float(s), "gain": float(g), "stiffness_n_per_mm": float(k)}
        for s, g, k in zip(slack, gain, weights)
        if k > 0.0
    ]
    return springs, elastic, predicted


def _fit_ylf_axis(path, *, run_replay=True):
    elong, force, tags = _load_stretch_csv(path)
    length = YLF_GAUGE_MM * (1.0 + elong)
    low, high = float(length.min()), float(length.max())
    left = low + 0.4 * (high - low)
    right = low + 0.6 * (high - low)
    springs, elastic, predicted = fit_tension_single_cycle(length, force, low, high, left, right)

    holdout = (length > left) & (length < right)
    metrics = {}
    for branch in ("loading", "unloading"):
        sel = holdout & (tags == branch)
        if sel.any():
            metrics[branch] = {
                "n": int(sel.sum()),
                "elastic": errors(elastic[sel], force[sel]),
                "history": errors(predicted[sel], force[sel]),
            }

    load_mask = tags == "loading"
    unload_mask = tags == "unloading"
    work_load = float(np.trapezoid(force[load_mask], length[load_mask])) if load_mask.sum() > 1 else 0.0
    work_unload = float(np.trapezoid(force[unload_mask], length[unload_mask])) if unload_mask.sum() > 1 else 0.0
    # Signed loop work over full ordered sequence (mJ = N * mm).
    loop_work_mJ = float(np.trapezoid(force, length))

    result = {
        "samples": int(len(length)),
        "max_elongation": float(elong.max()),
        "max_force_N": float(force.max()),
        "domain_mm": [low, high],
        "holdout_length_mm": [left, right],
        "loading_work_mJ": work_load,
        "unloading_work_mJ": work_unload,
        "loop_work_mJ": loop_work_mJ,
        "full_elastic": errors(elastic, force),
        "full_history": errors(predicted, force),
        "holdout_metrics": metrics,
        "spring_count": len(springs),
        "springs": springs,
    }
    if run_replay and springs:
        result["rust_max_abs_error_N"] = replay(springs, length, predicted)
    return result


def _fit_poisson_csv(path):
    elong, comp = [], []
    with path.open(encoding="utf-8-sig", newline="") as fp:
        for row in csv.DictReader(fp):
            e = float(row["elongation"])
            c = float(row["compression"])
            if e > 0.0 and np.isfinite(e) and np.isfinite(c):
                elong.append(e)
                comp.append(c)
    if not elong:
        return {"samples": 0, "raw_poisson": None, "clamped_poisson": 0.0, "mae_compression": None}
    e_arr = np.asarray(elong, dtype=float)
    c_arr = np.asarray(comp, dtype=float)
    nu_raw = float(np.dot(e_arr, c_arr) / np.dot(e_arr, e_arr))
    mae = float(np.mean(np.abs(c_arr - nu_raw * e_arr)))
    return {
        "samples": int(e_arr.size),
        "max_elongation": float(e_arr.max()),
        "max_compression": float(c_arr.max()),
        "raw_poisson": nu_raw,
        "clamped_poisson": float(np.clip(nu_raw, 0.0, 0.95)),
        "mae_compression": mae,
    }


def _fit_bias_shear(path):
    elong, force, tags = _load_stretch_csv(path)
    load = tags == "loading"
    e_load = elong[load]
    t_load = force[load] / (YLF_WIDTH_MM / 1000.0)  # N/m
    regime = (e_load >= 0.05) & (e_load <= 0.30)
    if regime.sum() < 2:
        regime = e_load > 0.0
    x = e_load[regime]
    y = t_load[regime]
    if x.size < 2 or np.dot(x, x) <= 0.0:
        return {"samples": int(x.size), "shear_n_m": 0.0, "slope_n_m": 0.0, "mae_n_m": None}
    slope = float(np.dot(x, y) / np.dot(x, x))
    shear = float(np.clip(0.25 * max(slope, 0.0), 0.0, 1e6))
    mae = float(np.mean(np.abs(y - slope * x)))
    return {
        "samples": int(x.size),
        "regime_elongation": [float(x.min()), float(x.max())],
        "slope_n_m": slope,
        "shear_n_m": shear,
        "mae_n_m": mae,
    }


def _summarize_pearloop(path):
    distances, heights, widths, ratios = [], [], [], []
    with path.open(encoding="utf-8-sig", newline="") as fp:
        for row in csv.DictReader(fp):
            d = float(row["distance"])
            h = float(row["loop_height"])
            w = float(row["loop_width"])
            if np.isfinite(d) and np.isfinite(h) and np.isfinite(w) and w > 0.0:
                distances.append(d)
                heights.append(h)
                widths.append(w)
                ratios.append(h / w)
    if not ratios:
        return {"samples": 0}
    d_arr = np.asarray(distances, dtype=float)
    h_arr = np.asarray(heights, dtype=float)
    r_arr = np.asarray(ratios, dtype=float)
    idx_ref = int(np.argmin(np.abs(d_arr - 0.06)))
    return {
        "samples": int(r_arr.size),
        "distance_range_m": [float(d_arr.min()), float(d_arr.max())],
        "aspect_ratio_min": float(r_arr.min()),
        "aspect_ratio_median": float(np.median(r_arr)),
        "aspect_ratio_max": float(r_arr.max()),
        "ref_distance_m": float(d_arr[idx_ref]),
        "ref_loop_height_m": float(h_arr[idx_ref]),
        "ref_aspect_ratio": float(r_arr[idx_ref]),
    }


def _parse_yarn_spec(name, yarns_meta):
    meta = yarns_meta.get(name, {})
    denier = float(meta.get("denier_g_9000m", 0.0))
    if denier <= 0.0:
        m = re.search(r"(\d+(?:\.\d+)?)\s*D", name)
        denier = float(m.group(1)) if m else 20.0
    fm = re.search(r"/\s*(\d+)\s*F", name)
    filaments = int(fm.group(1)) if fm else 1
    return {
        "material": name,
        "linear_density": denier,
        "unit": "D",
        "filaments": max(filaments, 1),
    }


def _select_ylf_fabrics(fabrics_meta, *, fabrics_arg=None, all_fabrics=False):
    if all_fabrics:
        return sorted(fabrics_meta.keys())
    if fabrics_arg:
        selected = [x.strip() for x in fabrics_arg.split(",") if x.strip()]
        missing = [x for x in selected if x not in fabrics_meta]
        if missing:
            raise ValueError(f"Unknown fabric IDs: {', '.join(missing)}")
        return selected
    elastane_sj = [
        name
        for name, info in sorted(fabrics_meta.items())
        if name.startswith("SJ")
        and any(
            any(k in c["name"].lower() for k in ("spandex", "lycra", "elastane"))
            for c in info.get("composition", [])
        )
    ]
    return elastane_sj if elastane_sj else sorted(fabrics_meta.keys())


def yarn_level(folder, out, *, fabrics_arg=None, all_fabrics=False, run_replay=True):
    data_dir = folder / "data" if (folder / "data" / "fabrics.json").is_file() else folder
    fabrics_path = data_dir / "fabrics.json"
    yarns_path = data_dir / "yarns.json"
    fabrics_meta = json.loads(fabrics_path.read_text(encoding="utf-8"))
    yarns_meta = json.loads(yarns_path.read_text(encoding="utf-8"))
    selected = _select_ylf_fabrics(fabrics_meta, fabrics_arg=fabrics_arg, all_fabrics=all_fabrics)

    profiles_dir = out / "profiles"
    profiles_dir.mkdir(parents=True, exist_ok=True)

    results = {}
    summary_rows = []
    file_hashes = {
        "fabrics.json": sha256_file(fabrics_path),
        "yarns.json": sha256_file(yarns_path),
    }

    for name in selected:
        info = fabrics_meta[name]
        rep_w, rep_h = [float(x) for x in info["repeat_size_mm"]]
        wales_per_cm = 10.0 / rep_w
        courses_per_cm = 10.0 / rep_h

        weft_path = data_dir / info["stretch"]["weft"]
        warp_path = data_dir / info["stretch"]["warp"]
        bias_path = data_dir / info["stretch"]["bias"]
        for p in (weft_path, warp_path, bias_path):
            file_hashes[str(p.relative_to(data_dir))] = sha256_file(p)

        weft_fit = _fit_ylf_axis(weft_path, run_replay=run_replay)
        warp_fit = _fit_ylf_axis(warp_path, run_replay=run_replay)
        bias_shear = _fit_bias_shear(bias_path)

        poisson = {}
        for direction in ("weft", "warp", "bias"):
            p = data_dir / info["poisson"][direction]
            file_hashes[str(p.relative_to(data_dir))] = sha256_file(p)
            poisson[direction] = _fit_poisson_csv(p)

        pearloop = {}
        for direction in ("weft", "warp", "bias"):
            p = data_dir / info["pearloop"][direction]
            file_hashes[str(p.relative_to(data_dir))] = sha256_file(p)
            pearloop[direction] = _summarize_pearloop(p)

        # Build a schema-valid candidate IndustrialSpec (external output only).
        primary_comp = max(info["composition"], key=lambda c: float(c.get("percentage", 0.0)))
        poisson_clamped = float(
            np.clip(
                np.mean(
                    [
                        poisson["weft"]["clamped_poisson"],
                        poisson["warp"]["clamped_poisson"],
                    ]
                ),
                0.0,
                0.95,
            )
        )
        candidate_spec = {
            "version": 1,
            "fabric_source": "measured",
            "covering": "Plain",
            "components": [_parse_yarn_spec(primary_comp["name"], yarns_meta)],
            "relaxed_circumference_mm": YLF_WIDTH_MM,
            "relaxed_length_mm": YLF_GAUGE_MM,
            "wales_per_cm": round(wales_per_cm, 4),
            "courses_per_cm": round(courses_per_cm, 4),
            "loop_length_mm": round(2.0 * (rep_w + rep_h), 4),
            "tension": {
                "hoop": {
                    "gauge_mm": YLF_GAUGE_MM,
                    "width_mm": YLF_WIDTH_MM,
                    "springs": weft_fit["springs"][:128],
                },
                "axial": {
                    "gauge_mm": YLF_GAUGE_MM,
                    "width_mm": YLF_WIDTH_MM,
                    "springs": warp_fit["springs"][:128],
                },
                "stiffness_scale": [1.0, 1.0],
                "previous_peak": [1.0, 1.0],
                "coupling_n_m": 0.0,
                "shear_n_m": round(bias_shear["shear_n_m"], 4),
                "poisson": round(poisson_clamped, 4),
                "contact": True,
                "half_response_n_m": 12.0,
            },
        }
        profile_path = profiles_dir / f"{name}.industrial.json"
        has_profile = bool(weft_fit["springs"] and warp_fit["springs"])
        if has_profile:
            profile_path.write_text(
                json.dumps(candidate_spec, ensure_ascii=False, indent=2, allow_nan=False),
                encoding="utf-8",
            )

        results[name] = {
            "composition": info["composition"],
            "density_g_m2": float(info["density_g_m2"]),
            "density_kg_m2": float(info["density_g_m2"]) / 1000.0,
            "thickness_mm": float(info["thickness_mm"]),
            "repeat_size_mm": [rep_w, rep_h],
            "wales_per_cm": wales_per_cm,
            "courses_per_cm": courses_per_cm,
            "finishes": info.get("finishes", []),
            "weft": weft_fit,
            "warp": warp_fit,
            "bias_shear": bias_shear,
            "poisson": poisson,
            "pearloop": pearloop,
            "candidate_profile": str(profile_path.relative_to(out))
            if has_profile
            else None,
        }

        def _holdout_mae(axis_fit, branch, model):
            m = axis_fit["holdout_metrics"].get(branch)
            return m[model]["mae_N"] if m else ""

        summary_rows.append(
            {
                "fabric": name,
                "density_g_m2": info["density_g_m2"],
                "thickness_mm": info["thickness_mm"],
                "weft_load_elastic_mae_N": _holdout_mae(weft_fit, "loading", "elastic"),
                "weft_load_history_mae_N": _holdout_mae(weft_fit, "loading", "history"),
                "weft_unload_elastic_mae_N": _holdout_mae(weft_fit, "unloading", "elastic"),
                "weft_unload_history_mae_N": _holdout_mae(weft_fit, "unloading", "history"),
                "weft_rust_max_err_N": weft_fit.get("rust_max_abs_error_N", ""),
                "warp_load_elastic_mae_N": _holdout_mae(warp_fit, "loading", "elastic"),
                "warp_load_history_mae_N": _holdout_mae(warp_fit, "loading", "history"),
                "warp_unload_elastic_mae_N": _holdout_mae(warp_fit, "unloading", "elastic"),
                "warp_unload_history_mae_N": _holdout_mae(warp_fit, "unloading", "history"),
                "warp_rust_max_err_N": warp_fit.get("rust_max_abs_error_N", ""),
                "poisson_weft_raw": poisson["weft"]["raw_poisson"],
                "poisson_warp_raw": poisson["warp"]["raw_poisson"],
                "bias_shear_n_m": bias_shear["shear_n_m"],
                "pearloop_weft_ref_ratio": pearloop["weft"].get("ref_aspect_ratio", ""),
                "pearloop_warp_ref_ratio": pearloop["warp"].get("ref_aspect_ratio", ""),
            }
        )

    if summary_rows:
        with (out / "yarn_level_summary.csv").open("w", newline="", encoding="utf-8") as fp:
            writer = csv.DictWriter(fp, fieldnames=list(summary_rows[0].keys()))
            writer.writeheader()
            writer.writerows(summary_rows)

    return {
        "source": "https://mslab.es/projects/YarnLevelFabrics/",
        "credit": "Georg Sperl, Rosa M. Sánchez-Banderas, Manwen Li, Chris Wojtan, Miguel A. Otaduy (SIGGRAPH 2022)",
        "license": "MIT",
        "kind": "measured",
        "status": "industrial activewear knit benchmark, not a calibrated sheer hosiery recipe",
        "specimen_dimensions_mm": {"gauge_mm": YLF_GAUGE_MM, "width_mm": YLF_WIDTH_MM},
        "repeat_orientation_note": "wales_per_cm = 10/repeat_size_mm[0] (weft), courses_per_cm = 10/repeat_size_mm[1] (warp)",
        "selected_fabrics": selected,
        "files_sha256": file_hashes,
        "fabrics": results,
    }


def _srgb_to_linear(arr):
    a = np.clip(arr.astype(np.float64), 0.0, 1.0)
    return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)


def rt_pair(folder, out):
    """Proxy analysis of paired sRGB reflection/transmission PNGs (e.g. FabricBTDF-Recovery).

    No blank-exposure normalization is available, so values are tagged as
    uncalibrated relative R/T proxies rather than absolute BTDF/transmittance.
    """
    try:
        from PIL import Image
    except ImportError as exc:
        raise RuntimeError(
            "rt-pair mode requires Pillow (e.g. run with `uv run --with pillow ...`)"
        ) from exc

    r_files = sorted(folder.glob("*_R.png"))
    pairs = []
    for r_path in r_files:
        stem = r_path.name[: -len("_R.png")]
        t_path = folder / f"{stem}_T.png"
        if not t_path.is_file():
            continue
        r_img = np.asarray(Image.open(r_path).convert("RGB"), dtype=np.float64) / 255.0
        t_img = np.asarray(Image.open(t_path).convert("RGB"), dtype=np.float64) / 255.0
        if r_img.shape != t_img.shape:
            raise ValueError(f"Mismatched R/T dimensions for {stem}: {r_img.shape} vs {t_img.shape}")
        weights = np.array([0.2126, 0.7152, 0.0722])
        r_lum = _srgb_to_linear(r_img) @ weights
        t_lum = _srgb_to_linear(t_img) @ weights
        r_mean = float(r_lum.mean())
        t_mean = float(t_lum.mean())
        r_std = float(r_lum.std())
        t_std = float(t_lum.std())
        pairs.append(
            {
                "sample_id": stem,
                "height": int(r_img.shape[0]),
                "width": int(r_img.shape[1]),
                "sha256_r": sha256_file(r_path),
                "sha256_t": sha256_file(t_path),
                "r_mean": r_mean,
                "r_std": r_std,
                "r_contrast": float(r_std / r_mean) if r_mean > 0 else None,
                "r_p05_p50_p95": np.percentile(r_lum, [5, 50, 95]).tolist(),
                "t_mean": t_mean,
                "t_std": t_std,
                "t_contrast": float(t_std / t_mean) if t_mean > 0 else None,
                "t_p05_p50_p95": np.percentile(t_lum, [5, 50, 95]).tolist(),
                "t_over_r_ratio": float(t_mean / r_mean) if r_mean > 0 else None,
            }
        )
    if not pairs:
        raise ValueError(f"No *_R.png / *_T.png pairs found in {folder}")

    with (out / "rt_pair_summary.csv").open("w", newline="", encoding="utf-8") as fp:
        fields = [
            "sample_id",
            "width",
            "height",
            "r_mean",
            "r_contrast",
            "t_mean",
            "t_contrast",
            "t_over_r_ratio",
        ]
        writer = csv.DictWriter(fp, fieldnames=fields)
        writer.writeheader()
        for row in pairs:
            writer.writerow({k: row[k] for k in fields})

    return {
        "source": "https://github.com/lxtyin/FabricBTDF-Recovery",
        "credit": "Yingjie Tang, Zixuan Li, Miloš Hašan, Jian Yang, Beibei Wang (SIGGRAPH 2024)",
        "kind": "proxy_uncalibrated_srgb_rt_pair",
        "radiometric_calibration": False,
        "notes": "No blank-exposure normalization; inverse-sRGB linearized relative R/T ratios for woven fabrics only.",
        "pair_count": len(pairs),
        "pairs": pairs,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["zenodo", "optics", "yarn-level", "rt-pair"])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--fabrics", default=None, help="Comma-separated fabric IDs for yarn-level")
    parser.add_argument("--all-fabrics", action="store_true", help="Analyze all fabrics in yarn-level")
    args = parser.parse_args()
    folder, out = args.folder.resolve(), args.out.resolve()
    if any(p.is_relative_to(ROOT) for p in (folder, out)):
        parser.error("Keep experimental inputs and reports outside the source tree")
    if out == folder:
        parser.error("Use a separate output directory")
    out.mkdir(parents=True, exist_ok=True)
    if args.mode == "zenodo":
        report = zenodo(folder, out)
    elif args.mode == "optics":
        report = optics(folder, out)
    elif args.mode == "yarn-level":
        report = yarn_level(
            folder, out, fabrics_arg=args.fabrics, all_fabrics=args.all_fabrics
        )
    else:
        report = rt_pair(folder, out)
    target = out / (args.mode + ".json")
    target.write_text(
        json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False), encoding="utf-8"
    )
    print(target)


if __name__ == "__main__":
    main()
