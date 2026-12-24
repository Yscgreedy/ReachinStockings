# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "OpenEXR==3.5.5"]
# ///
"""Compare GPU angular response to local UBOFAB19 stretch nylon. No downloads."""

import argparse
import csv
import hashlib
import json
import os
import re
import subprocess
from pathlib import Path

import numpy as np
import OpenEXR
from scipy.io import loadmat

ROOT = Path(__file__).resolve().parents[1]
SOURCE = "https://cg.cs.uni-bonn.de/btf/UBOFAB19/val/html/mat0216.html"
FILES = {
    "pan.exr": "A8EDE57DC9D8C61448A1A66DAEC073E8653172966AE4D871A87A5B2E3AAF2CF1",
    "calibration.mat": "2E9EA44F10AB15F59731FFB823013630BB0477152B3A900743B8DD74563639E0",
    "xyz_rot000.exr": "199222D8012641323390843E5F5BFA0F01B5BD75B0A4F6FCC5C027265A497045",
}


def observations(folder):
    paths = {key: folder / ("mat0216_" + key) for key in FILES}
    for key, path in paths.items():
        with path.open("rb") as fp:
            if hashlib.file_digest(fp, "sha256").hexdigest().upper() != FILES[key]:
                raise ValueError(f"Unexpected revision or incomplete file: {path}")
    calibration = loadmat(paths["calibration.mat"], simplify_cells=True)
    xyz = OpenEXR.File(str(paths["xyz_rot000.exr"]), separate_channels=True).channels()
    images = OpenEXR.File(str(paths["pan.exr"]), separate_channels=True).channels()
    roi = np.s_[195:228, 594:627]
    center = np.array([xyz[k + "_rot000"].pixels[roi].mean(dtype=float) for k in "xyz"])
    for name, image in sorted(images.items()):
        cv, il, rot = re.fullmatch(r"pan_cv([0-9]+)_il([0-9]+)_(rot[0-9]+)", name).groups()
        directions = []
        for label in ("cv" + cv, f"il{int(il):02d}"):
            vec = calibration[rot][label] - center
            directions.extend([*(vec / np.linalg.norm(vec)), 0.0])
        yield name, float(image.pixels[roi].mean(dtype=float)), directions


def compare(values, training):
    """Fit one offset and nonnegative scale per model on rot000 only."""
    observed = values[:, 0]
    result = {}
    for i, label in enumerate(["ggx_fuzz", "filament_fuzz"], 1):
        x = values[:, i]
        scale, offset = np.polyfit(x[training], observed[training], 1)
        if scale <= 0:
            raise ValueError("No positive calibration slope")
        err = (x * scale + offset - observed)[~training]
        result[label] = {
            "scale": float(scale),
            "offset": float(offset),
            "mae": float(np.abs(err).mean()),
            "rmse": float(np.sqrt(np.mean(err**2))),
            "peak_channel_index": int(np.argmax(x)),
        }
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    folder, out = args.folder.resolve(), args.out.resolve()
    if folder == out or any(p.is_relative_to(ROOT) for p in [folder, out]):
        parser.error("Use distinct input and output folders outside the repository")
    names, y, rays = zip(*observations(folder))
    rays = np.asarray(rays, dtype="<f4")
    if rays.shape != (388, 8) or not np.isfinite(rays).all() or not np.isfinite(y).all():
        raise ValueError("Bad sample or directions")
    out.mkdir(parents=True, exist_ok=True)
    path = out / "directions.bin"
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
            "REACHIN_FILAMENT_REPORT": str(out),
        },
    )
    pred = np.fromfile(out / "predicted.bin", dtype="<f4").reshape(388, 8)
    training = np.array([n.endswith("rot000") for n in names])
    metrics = compare(np.column_stack([y, pred[:, :2]]), training)
    for metric in metrics.values():
        metric["peak_channel"] = names[metric.pop("peak_channel_index")]
    report = {
        "source": SOURCE,
        "credit": "Merzbach et al. (2019), University of Bonn",
        "files_sha256": FILES,
        "sample_id": "UBOFAB19/mat0216",
        "kind": "measured",
        "observable": "mean panchromatic reflection, center 33x33",
        "assumption": "flat +Z normal, +X filament, nominal optical parameters",
        "transmission": None,
        "calibration_count": int(training.sum()),
        "holdout_count": int((~training).sum()),
        "measured_peak": names[int(np.argmax(y))],
        "metrics": metrics,
    }
    with (out / "reflection.csv").open("w", newline="", encoding="utf8") as f:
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
    (out / "reflection.json").write_text(
        json.dumps(report, indent=2, allow_nan=False), encoding="utf8"
    )
    print(metrics)


if __name__ == "__main__":
    main()
