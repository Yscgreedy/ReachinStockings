# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "OpenEXR==3.5.5"]
# ///
"""Compare GPU angular response to local UBOFAB19 stretch nylon samples. No downloads."""

import argparse
import csv
import hashlib
import json
import os
import re
import subprocess
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[1]
SOURCE_BASE = "https://cg.cs.uni-bonn.de/btf/UBOFAB19/val/html/{sample_id}.html"
KNOWN_FILES = {
    "mat0216": {
        "pan.exr": "A8EDE57DC9D8C61448A1A66DAEC073E8653172966AE4D871A87A5B2E3AAF2CF1",
        "calibration.mat": "2E9EA44F10AB15F59731FFB823013630BB0477152B3A900743B8DD74563639E0",
        "xyz_rot000.exr": "199222D8012641323390843E5F5BFA0F01B5BD75B0A4F6FCC5C027265A497045",
    }
}
PHI_GRID_DEG = [float(d) for d in range(0, 180, 15)]
ROUGH_GRID = [0.16, 0.24, 0.32, 0.45, 0.60]


def sha256_upper(path):
    with path.open("rb") as fp:
        return hashlib.file_digest(fp, "sha256").hexdigest().upper()


def center_roi(height, width, size=33):
    if height < size or width < size:
        raise ValueError(f"Image too small for {size}x{size} ROI: {height}x{width}")
    y0 = (height - size) // 2
    x0 = (width - size) // 2
    return y0, y0 + size, x0, x0 + size


def parse_metadata(txt_path):
    meta = {}
    if not txt_path.is_file():
        return meta
    for line in txt_path.read_text(encoding="utf-8", errors="replace").splitlines():
        if ":" in line:
            key, val = line.split(":", 1)
            meta[key.strip()] = val.strip()
    return meta


def detect_sample_id(folder):
    matches = sorted(folder.glob("*_pan.exr"))
    if len(matches) != 1:
        raise ValueError(f"Expected exactly one *_pan.exr in {folder}, found {len(matches)}")
    return matches[0].name[: -len("_pan.exr")]


def observations(folder, sample_id):
    import OpenEXR
    from scipy.io import loadmat

    required = ("pan.exr", "calibration.mat", "xyz_rot000.exr")
    paths = {key: folder / f"{sample_id}_{key}" for key in required}
    hashes = {}
    expected = KNOWN_FILES.get(sample_id)
    for key, path in paths.items():
        if not path.is_file():
            raise ValueError(f"Missing required file: {path}")
        digest = sha256_upper(path)
        if expected and digest != expected[key]:
            raise ValueError(f"Unexpected revision or incomplete file: {path}")
        hashes[key] = digest

    calibration = loadmat(paths["calibration.mat"], simplify_cells=True)
    xyz = OpenEXR.File(str(paths["xyz_rot000.exr"]), separate_channels=True).channels()
    images = OpenEXR.File(str(paths["pan.exr"]), separate_channels=True).channels()
    height, width = xyz["x_rot000"].pixels.shape[:2]
    y0, y1, x0, x1 = center_roi(height, width, 33)
    roi = np.s_[y0:y1, x0:x1]
    center = np.array([xyz[k + "_rot000"].pixels[roi].mean(dtype=float) for k in "xyz"])
    names, ys, rays = [], [], []
    for name, image in sorted(images.items()):
        m = re.fullmatch(r"pan_cv([0-9]+)_il([0-9]+)_(rot[0-9]+)", name)
        if not m:
            continue
        cv, il, rot = m.groups()
        directions = []
        for label in ("cv" + cv, f"il{int(il):02d}"):
            vec = calibration[rot][label] - center
            directions.extend([*(vec / np.linalg.norm(vec)), 0.0])
        names.append(name)
        ys.append(float(image.pixels[roi].mean(dtype=float)))
        rays.append(directions)
    if not names:
        raise ValueError(f"No pan_cv*_il*_rot* channels in {paths['pan.exr']}")
    return (
        names,
        np.asarray(ys, dtype=np.float64),
        np.asarray(rays, dtype="<f4"),
        hashes,
        {"image_shape": [height, width], "roi": [y0, y1, x0, x1]},
    )


def compare(values, training):
    """Fit one offset and nonnegative scale per model on rot000 only."""
    observed = values[:, 0]
    result = {}
    for i, label in enumerate(["ggx_fuzz", "filament_fuzz"], 1):
        x = values[:, i]
        scale, offset = np.polyfit(x[training], observed[training], 1)
        if scale <= 0:
            raise ValueError(f"No positive calibration slope for {label}")
        err = (x * scale + offset - observed)[~training]
        result[label] = {
            "scale": float(scale),
            "offset": float(offset),
            "mae": float(np.abs(err).mean()),
            "rmse": float(np.sqrt(np.mean(err**2))),
            "peak_channel_index": int(np.argmax(x)),
        }
    return result


def select_best_config(observed, pred_grid, training, configs):
    """Select (phi_deg, rough) minimizing rot000 training RMSE only (zero holdout leakage)."""
    best = {}
    for col, label in enumerate(["ggx_fuzz", "filament_fuzz"]):
        best_rmse = float("inf")
        best_entry = None
        for idx, (phi_deg, rough) in enumerate(configs):
            x = pred_grid[idx, :, col]
            if not np.isfinite(x).all() or np.std(x[training]) < 1e-12:
                continue
            scale, offset = np.polyfit(x[training], observed[training], 1)
            if scale <= 0:
                continue
            train_err = x[training] * scale + offset - observed[training]
            train_rmse = float(np.sqrt(np.mean(train_err**2)))
            if train_rmse < best_rmse:
                best_rmse = train_rmse
                hold_err = x[~training] * scale + offset - observed[~training]
                best_entry = {
                    "phi_deg": phi_deg,
                    "rough": rough,
                    "scale": float(scale),
                    "offset": float(offset),
                    "train_rmse": train_rmse,
                    "mae": float(np.abs(hold_err).mean()),
                    "rmse": float(np.sqrt(np.mean(hold_err**2))),
                    "peak_channel_index": int(np.argmax(x)),
                }
        if best_entry is None:
            raise ValueError(f"No valid calibration config for {label}")
        best[label] = best_entry
    return best


def run_gpu_rays(rays, out_dir):
    path = out_dir / "directions.bin"
    rays.tofile(path)
    subprocess.run(
        [
            "cargo",
            "test",
            "--release",
            "--locked",
            "-p",
            "reachin-gpu",
            "--lib",
            "filament_angular_sweep",
            "--",
            "--nocapture",
        ],
        cwd=ROOT,
        check=True,
        env={
            **os.environ,
            "REACHIN_REQUIRE_TEST_GPU": "1",
            "REACHIN_FILAMENT_DIRECTIONS": str(path),
            "REACHIN_FILAMENT_REPORT": str(out_dir),
        },
    )
    return np.fromfile(out_dir / "predicted.bin", dtype="<f4").reshape(len(rays), 8)


def evaluate_sample(folder, out_dir, *, sweep=True):
    sample_id = detect_sample_id(folder)
    out_dir.mkdir(parents=True, exist_ok=True)
    names, y, rays, hashes, roi_info = observations(folder, sample_id)
    meta = parse_metadata(folder / f"{sample_id}.txt")
    training = np.array([n.endswith("rot000") for n in names])
    if not training.any() or training.all():
        raise ValueError(f"Invalid train/holdout split for {sample_id}")

    # Nominal baseline: phi=0 (+X), rough=0.32 (matches original mat0216 protocol).
    n_rays = len(names)
    pred = run_gpu_rays(rays, out_dir)
    metrics = compare(np.column_stack([y, pred[:, :2]]), training)
    for metric in metrics.values():
        metric["peak_channel"] = names[metric.pop("peak_channel_index")]

    report = {
        "source": SOURCE_BASE.format(sample_id=sample_id),
        "credit": "Merzbach et al. (2019), University of Bonn",
        "files_sha256": hashes,
        "metadata": meta,
        "roi": roi_info,
        "sample_id": f"UBOFAB19/{sample_id}",
        "kind": "measured",
        "observable": "mean panchromatic reflection, center 33x33",
        "assumption": "flat +Z normal, +X filament, nominal optical parameters",
        "transmission": None,
        "calibration_count": int(training.sum()),
        "holdout_count": int((~training).sum()),
        "measured_peak": names[int(np.argmax(y))],
        "metrics": metrics,
    }

    if sweep:
        configs = [(phi, r) for phi in PHI_GRID_DEG for r in ROUGH_GRID]
        chunks = []
        for phi_deg, rough in configs:
            batch = rays.copy()
            batch[:, 3] = np.float32(np.deg2rad(phi_deg))
            batch[:, 7] = np.float32(rough)
            chunks.append(batch)
        all_rays = np.concatenate(chunks, axis=0)
        sweep_pred = run_gpu_rays(all_rays, out_dir)[:, :2].reshape(len(configs), n_rays, 2)
        calibrated = select_best_config(y, sweep_pred, training, configs)
        for entry in calibrated.values():
            entry["peak_channel"] = names[entry.pop("peak_channel_index")]
        report["calibrated_grid"] = {"phi_deg": PHI_GRID_DEG, "rough": ROUGH_GRID}
        report["calibrated_metrics"] = calibrated

    with (out_dir / "reflection.csv").open("w", newline="", encoding="utf8") as f:
        w = csv.writer(f)
        w.writerow(
            [
                "channel",
                "fit",
                "measured",
                "ggx_fuzz",
                "filament_fuzz",
                "ggx_scaled",
                "filament_scaled",
            ]
        )
        for n, fit, measured, p in zip(names, training, y, pred):
            scaled = [v["offset"] + v["scale"] * float(x) for x, v in zip(p[:2], metrics.values())]
            w.writerow([n, int(fit), measured, *p[:2], *scaled])

    (out_dir / "reflection.json").write_text(
        json.dumps(report, indent=2, allow_nan=False), encoding="utf8"
    )
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--no-sweep", action="store_true", help="Skip rot000 orientation/roughness sweep")
    args = parser.parse_args()
    folder, out = args.folder.resolve(), args.out.resolve()
    if folder == out or any(p.is_relative_to(ROOT) for p in [folder, out]):
        parser.error("Use distinct input and output folders outside the repository")
    out.mkdir(parents=True, exist_ok=True)

    direct = sorted(folder.glob("*_pan.exr"))
    if direct:
        report = evaluate_sample(folder, out, sweep=not args.no_sweep)
        print(json.dumps(report["metrics"], indent=2))
        if "calibrated_metrics" in report:
            print(json.dumps(report["calibrated_metrics"], indent=2))
        return

    subdirs = sorted(p for p in folder.iterdir() if p.is_dir() and list(p.glob("*_pan.exr")))
    if not subdirs:
        raise ValueError(f"No UBOFAB19 samples found in {folder}")

    reports = []
    summary_rows = []
    for sub in subdirs:
        rep = evaluate_sample(sub, out / sub.name, sweep=not args.no_sweep)
        reports.append(rep)
        row = {
            "sample_id": rep["sample_id"],
            "fabric_type": rep["metadata"].get("fabric type", ""),
            "glossiness": rep["metadata"].get("glossiness", ""),
            "f0": rep["metadata"].get("Fresnel F0", ""),
            "measured_peak": rep["measured_peak"],
            "nom_ggx_mae": rep["metrics"]["ggx_fuzz"]["mae"],
            "nom_ggx_rmse": rep["metrics"]["ggx_fuzz"]["rmse"],
            "nom_fil_mae": rep["metrics"]["filament_fuzz"]["mae"],
            "nom_fil_rmse": rep["metrics"]["filament_fuzz"]["rmse"],
            "nom_ggx_peak": rep["metrics"]["ggx_fuzz"]["peak_channel"],
            "nom_fil_peak": rep["metrics"]["filament_fuzz"]["peak_channel"],
        }
        if "calibrated_metrics" in rep:
            cg = rep["calibrated_metrics"]["ggx_fuzz"]
            cf = rep["calibrated_metrics"]["filament_fuzz"]
            row.update(
                {
                    "cal_ggx_phi_deg": cg["phi_deg"],
                    "cal_ggx_rough": cg["rough"],
                    "cal_ggx_mae": cg["mae"],
                    "cal_ggx_rmse": cg["rmse"],
                    "cal_fil_phi_deg": cf["phi_deg"],
                    "cal_fil_rough": cf["rough"],
                    "cal_fil_mae": cf["mae"],
                    "cal_fil_rmse": cf["rmse"],
                    "cal_ggx_peak": cg["peak_channel"],
                    "cal_fil_peak": cf["peak_channel"],
                }
            )
        summary_rows.append(row)

    with (out / "summary.csv").open("w", newline="", encoding="utf8") as fp:
        writer = csv.DictWriter(fp, fieldnames=list(summary_rows[0].keys()))
        writer.writeheader()
        writer.writerows(summary_rows)
    (out / "summary.json").write_text(
        json.dumps({"samples": summary_rows}, indent=2, allow_nan=False), encoding="utf8"
    )
    print(json.dumps(summary_rows, indent=2))


if __name__ == "__main__":
    main()
