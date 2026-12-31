"""Estimate an additive backing response on pinned #240 synthetic inputs only."""
import argparse
import hashlib
from pathlib import Path
from statistics import fmean
import sys
from tempfile import TemporaryDirectory

import check_image_observations as contract
from check_image_observations import require


def estimate(report, captures):
    """Use only validated linear crop means. The generator settings are not inputs."""
    require(report["evidence"] == "synthetic_analytic_only" and
            report["holdout_status"] == "qualified_declared_input_groups" and
            report["holdout_axis"] == "lighting" and
            report["groups"] == {"front": "train", "raking": "holdout"},
            "requires the analytic lighting split")
    pairs = report["matched_backing_inputs"]
    require(len(pairs) == 4, "expected two repeats per lighting condition")
    rows = []
    for key, pair in sorted(pairs.items()):
        group = pair["group_id"]
        require(pair["status"] == "paired_input_candidate" and
                pair["split"] == report["groups"][group] and set(pair["rois"]) == {"calf", "cuff"},
                "incomplete or unqualified pair")
        ids = {c["role"]: c["capture_id"] for c in captures if c["pair_id"] == key}
        require(set(ids) == set(contract.ROLES), "missing backing role")
        for anchor in sorted(pair["rois"]):
            means = {}
            for role, cid in ids.items():
                obs = report["observations"][cid]
                roi = obs["rois"][anchor]
                require(obs["group_id"] == group and obs["split"] == pair["split"] and
                        obs["sample_id"] == "CHARCOAL82D" and
                        roi["pixel_evidence"] == "analytic_exact_crop" and
                        roi["status"] == "linear_input_candidate", "wrong source or ROI")
                means[role] = roi["linear_metrics"]["mean_rgb"]
            row = {"pair_id": key, "capture_ids": ids, "anchor": anchor,
                   "group": group, "split": pair["split"]}
            for role in ("bare", "sample"):
                row[role + "_delta_rgb"] = [
                    w - b for w, b in zip(means[role + "_white"], means[role + "_black"], strict=True)
                ]
            rows.append(row)

    def values(split):
        selected = [r for r in rows if r["split"] == split]
        require(len(selected) == 4, "incomplete lighting group")
        return [x for r in selected for x in r["sample_delta_rgb"]]

    train = values("train")
    gain = fmean(train)
    holdout = values("holdout")
    return {
        "schema": "reachin.synthetic-backing-handoff.v2",
        "evidence": report["evidence"], "manifest_sha256": report["manifest_sha256"],
        "references": report["references"], "groups": report["groups"],
        "encoding": "scene_linear_rec709_float32", "rows": rows,
        "train_backing_gain": gain, "train_mae": fmean(abs(x - gain) for x in train),
        "holdout_mae": fmean(abs(x - gain) for x in holdout),
        "recipe_fit": "rejected", "reason": "no_independent_material_probe_channels",
        "transmittance": None, "physical_calibration": "not_performed",
        "unidentified": ["denier", "roughness", "composition", "mechanics"],
    }


def handoff(manifest, gains):
    # Trust only this local generator for the role map and capture settings.
    # Validate the caller's actual files, not the regenerated sidecars.
    with TemporaryDirectory() as tmp:
        reference = contract.make_synthetic(Path(tmp) / "control", paired_gains=gains)
        payload = contract.read_json_bytes(reference)
        digest = hashlib.sha256(payload).hexdigest()
        captures = contract.parse_json(payload)["observations"]
    report = contract.validate(manifest, expected_synthetic_sha256=digest)
    return estimate(report, captures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--control-gains", nargs=2, type=float, default=(.23, .23),
                        metavar=("FRONT", "RAKING"), help="fixture identity only")
    args = parser.parse_args()
    try:
        result = handoff(args.manifest, args.control_gains)
        contract.write_new(args.out, result)
    except (contract.ValidationError, OSError, ValueError, TypeError, KeyError,
            AttributeError, OverflowError) as exc:
        print("Invalid synthetic control or destination:", type(exc).__name__, file=sys.stderr)
        return 1
    print("synthetic_analytic_only recipe_fit=rejected")
    return 0


if __name__ == "__main__":
    sys.exit(main())
