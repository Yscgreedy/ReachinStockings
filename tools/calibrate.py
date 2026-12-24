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


def check_source(folder):
    for name, expected in FILES.items():
        with (folder / name).open("rb") as fp:
            if hashlib.file_digest(fp, "sha256").hexdigest() != expected:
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["zenodo", "optics"])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    folder, out = args.folder.resolve(), args.out.resolve()
    if any(p.is_relative_to(ROOT) for p in (folder, out)):
        parser.error("Keep experimental inputs and reports outside the source tree")
    if out == folder:
        parser.error("Use a separate output directory")
    out.mkdir(parents=True, exist_ok=True)
    report = (zenodo if args.mode == "zenodo" else optics)(folder, out)
    target = out / (args.mode + ".json")
    target.write_text(
        json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False), encoding="utf-8"
    )
    print(target)


if __name__ == "__main__":
    main()
