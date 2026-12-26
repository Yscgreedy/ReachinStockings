# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5", "h5py==3.16.0", "scipy==1.18.1"]
# ///
"""Offline #19 design checks. No inferred parameters are written to production."""

import argparse
import csv
import json
import subprocess
from pathlib import Path

import numpy as np
from calibrate import ROOT, optics, replay, spring_basis
from scipy.optimize import least_squares, nnls


def sensitivity(jac, sigma, held):
    """Local linear propagation with independent equal-variance observations."""
    if not np.isfinite(sigma) or sigma <= 0:
        raise ValueError("Expected positive measurement SD")
    jac, held = np.asarray(jac, float), np.asarray(held, float)
    if (
        jac.ndim != 2 or held.ndim != 2
        or min(jac.shape) == 0 or held.shape[1] != jac.shape[1]
        or not np.isfinite(jac).all() or not np.isfinite(held).all()
    ):
        raise ValueError("Expected finite nonempty training Jacobian and matching prediction columns")
    _, s, vt = np.linalg.svd(jac, full_matrices=False)
    rank = int(np.sum(s > s[0] * 1e-9))
    result = {
        "rank": rank,
        "singular_values": s.tolist(),
        "column_norms": np.linalg.norm(jac, axis=0).tolist(),
    }
    if rank == jac.shape[1]:
        root = vt.T * (sigma / s)
        result.update(
            condition=float(s[0] / s[-1]),
            parameter_sd=np.linalg.norm(root, axis=1).tolist(),
            prediction_sd=np.linalg.norm(held @ root, axis=1).tolist(),
            weakest_direction=vt[-1].tolist(),
        )
    return result


def mechanics():
    # Same slack: the loading envelope only measures a weighted sum of stiffnesses.
    gain = np.array([1.0, 0.5, 0.1])
    slack = np.full(3, 100.0)
    stiffness = np.array([0.1, 0.25, 0.4])
    length = np.r_[100:121, 119:99:-1, 101:116, 114:99:-1]
    basis = spring_basis(length, slack, gain)
    force = basis @ stiffness
    train, held = basis[:41], basis[41:]
    fit, _ = nnls(train, force[:41])
    springs = [
        {"slack_mm": float(x), "gain": float(g), "stiffness_n_per_mm": float(k)}
        for x, g, k in zip(slack, gain, fit)
    ]
    elastic, _ = nnls(train[:, :1], force[:41])
    return {
        "kind": "synthetic",
        "sigma_N": 0.01,
        "gains": gain.tolist(),
        "slack_mm": 100,
        "truth_N_per_mm": stiffness.tolist(),
        "fit_N_per_mm": fit.tolist(),
        "loading": sensitivity(train[:21], 0.01, held),
        "full_cycle": sensitivity(train, 0.01, held),
        "rust_max_error_N": replay(springs, length, basis @ fit),
        "holdout_mae_N": float(np.mean(abs(held @ fit - force[41:]))),
        "elastic_mae_N": float(np.mean(abs(held[:, :1] @ elastic - force[41:]))),
    }


def transmit(degrees, params):
    # Total camera-side transmission (hole + yarn) in Filament::budget.
    coverage, beer, eta = params
    mu = np.cos(np.deg2rad(degrees))
    mt = np.sqrt(1 - (1 - mu**2) / eta**2)
    rs = (mu - eta * mt) / (mu + eta * mt)
    rp = (eta * mu - mt) / (eta * mu + mt)
    return 1 - coverage + coverage * (1 - (rs**2 + rp**2) / 2) ** 2 * beer ** (1 / mt)


def optical_jacobian(x, params):
    p = np.asarray(params)
    return np.column_stack(
        [(transmit(x, p + d) - transmit(x, p - d)) / 2e-6 for d in np.eye(3) * 1e-6]
    )


def fit_optics(degrees, values, sigma):
    x, y = np.abs(np.asarray(degrees, float)), np.asarray(values, float)
    if (
        x.ndim != 1
        or x.shape != y.shape
        or not np.isfinite(x).all()
        or not np.isfinite(y).all()
        or (x >= 90).any()
        or (y < 0).any()
    ):
        raise ValueError(
            "Expected finite front-facing angles and nonnegative transmission"
        )
    if not np.isfinite(sigma) or sigma <= 0:
        raise ValueError("Expected positive measurement SD")
    # CSV angles are nominal acquisition-condition labels. Hold out both
    # signs and all repeats of the exact 60-degree condition.
    test = x == 60
    train = ~test
    if not test.any() or len(np.unique(x[train])) < 3:
        raise ValueError("Need 60 degrees and three other distinct absolute angles")
    result = least_squares(
        lambda p: transmit(x[train], p) - y[train],
        [0.5, 0.5, 1.5],
        bounds=([0, 1e-5, 1.35], [1, 1, 1.85]),
        gtol=1e-13,
    )
    if not result.success:
        raise ValueError(result.message)
    p = result.x
    jac = optical_jacobian(x, p)
    info = sensitivity(jac[train], sigma, jac[test])
    if result.active_mask.any():
        info.pop("parameter_sd", None)
        info.pop("prediction_sd", None)
    train_residual = transmit(x[train], p) - y[train]
    # Radiance ratios can exceed one because of measurement noise or geometry.
    # Keep these observations (do not clip or discard), and disclose them.
    return {
        "parameter_names": ["coverage", "beer_normal", "ior"],
        "parameters": p.tolist(),
        "bound_active": result.active_mask.tolist(),
        "train_deg": x[train].tolist(),
        "sigma_T": sigma,
        "sensitivity": info,
        "train_mae_T": float(np.mean(abs(train_residual))),
        "train_rmse_T": float(np.sqrt(np.mean(train_residual**2))),
        "observations_above_one": {
            "train": int(np.sum(y[train] > 1)),
            "holdout": int(np.sum(y[test] > 1)),
        },
        "holdout_deg": x[test].tolist(),
        "holdout_T": y[test].tolist(),
        "prediction_T": float(transmit(60, p)),
        "holdout_mae": float(np.mean(abs(transmit(60, p) - y[test]))),
        "constant_mae": float(np.mean(abs(y[train].mean() - y[test]))),
    }


def rust_probe():
    output = subprocess.check_output(
        [
            "cargo",
            "run",
            "--locked",
            "--release",
            "--quiet",
            "-p",
            "reachin-textile",
            "--example",
            "optical_reference",
            "--",
            "--vectors",
        ],
        cwd=ROOT,
        text=True,
    )
    rows = [
        r
        for r in csv.DictReader(output.splitlines())
        if r["axis"] == "T"
        and r["scan"] == "view"
        and float(r["hoop"]) == float(r["axial"]) == 1
    ]
    t = {}
    for r in rows:
        angle = float(r["angle_deg"])
        value = float(r["hole"]) + float(r["yarn"])
        if angle in t or not np.isfinite(angle) or not np.isfinite(value) or not 0 <= value <= 1:
            raise ValueError("Invalid or duplicate Rust optical reference sample")
        t[angle] = value
    if set(t) != set(np.arange(-89, 89.5, 0.5)):
        raise ValueError("Incomplete Rust optical reference view sweep")
    angles = np.array([0, 15, 30, 45, 60, 70, 80])
    values = [t[a] for a in angles]
    result = fit_optics(angles, values, 0.002)
    p = result["parameters"]
    # Compare equal observation counts for narrow and wide training sweeps.
    designs = {}
    for name, x in [
        ("normal", [0] * 6),
        ("narrow", [0, 6, 12, 18, 24, 30]),
        ("wide", [0, 15, 30, 45, 70, 80]),
    ]:
        j = optical_jacobian(x + [60], p)
        designs[name] = sensitivity(j[:-1], 0.002, j[-1:])
    return {
        "kind": "synthetic",
        "reference": "asset-v1 black, relaxed calf, T/view",
        "observed_T": values,
        "angles_deg": angles.tolist(),
        "fit": result,
        "designs": designs,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--optics", type=Path)
    parser.add_argument("--sigma-t", type=float)
    args = parser.parse_args()
    out = args.out.resolve()
    if out.is_relative_to(ROOT):
        parser.error("Store reports outside the source tree")
    if (args.optics is None) != (args.sigma_t is None):
        parser.error("Supply --optics and --sigma-t together")
    if args.sigma_t is not None and (not np.isfinite(args.sigma_t) or args.sigma_t <= 0):
        parser.error("Supply a finite positive --sigma-t")
    target = out / "identifiability.json"
    if target.exists() or target.is_symlink():
        parser.error("Existing report: choose another output folder")
    folder = args.optics.resolve() if args.optics else None
    if folder is not None and (folder.is_relative_to(ROOT) or out.is_relative_to(folder)):
        parser.error("Use an external sample and a separate report folder")
    report = {
        "status": "uncalibrated",
        "mechanics": mechanics(),
        "optical": rust_probe(),
    }
    if folder is not None:
        data = optics(folder, out)
        rows = data["observations"]
        data["fit"] = fit_optics(
            [r["angle_deg"] for r in rows],
            [r["transmission"] for r in rows],
            args.sigma_t,
        )
        report["sample_diagnostic"] = data
    encoded = json.dumps(report, indent=2, allow_nan=False, ensure_ascii=False)
    out.mkdir(exist_ok=True, parents=True)
    # Exclusive creation also protects against a pre-existing symlink or
    # another writer between the preflight and completion of this report.
    with target.open("x", encoding="utf-8") as fp:
        fp.write(encoded)


if __name__ == "__main__":
    main()
