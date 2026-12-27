# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13", "numpy>=1.26,<3", "OpenEXR>=3.3,<4"]
# ///
"""Render the neutral #231 CLI packages with Blender 5.3.0 Cycles CPU."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

import numpy as np
import OpenEXR
from PIL import Image

import run_hosiery_samples as cpu
from run_hosiery_samples import contract, load_json, require, sha256, write_json

WORKER = Path(__file__).resolve().with_name("hosiery_blender_worker.py")


def display(rgb):
    x = np.clip(rgb.astype(np.float64), 0, 1)
    encoded = np.where(x <= 0.0031308, 12.92 * x, 1.055 * x ** (1 / 2.4) - 0.055)
    return np.floor(encoded * 255 + 0.5).astype(np.uint8)


def read_rgb(path, size):
    with OpenEXR.File(str(path), separate_channels=True) as file:
        channels = file.channels()
        require(len(file.parts) == 1 and set(channels) == set("RGB"), "expected single RGB EXR")
        rgb = np.stack([channels[c].pixels for c in "RGB"], axis=-1)
    require(rgb.shape == (*reversed(size), 3) and rgb.dtype == np.float32,
            "wrong resolution or non-FLOAT EXR")
    require(np.isfinite(rgb).all() and rgb.max() > 0, "nonfinite or empty frame")
    return rgb


def schedule(inputs):
    return [(g, seed, f"{g['id']}-{seed}") for g in inputs["lighting"]["groups"]
            for seed in inputs["repeat_seeds"]]


def measure(folder, inputs, body, spp):
    worker = load_json(folder / "worker.json")
    require((worker["version"], worker["device"], worker["body"], worker["samples"]) ==
            ("5.3.0", "CPU", body, spp), "worker configuration mismatch")
    plan = schedule(inputs)
    require([r["stem"] for r in worker["frames"]] == [s for _, _, s in plan],
            "missing or reordered frames")
    frames = []
    references = {}
    for (group, seed, stem), run in zip(plan, worker["frames"]):
        require(cpu.finite(run["seconds"]) and run["seconds"] >= 0, "invalid render cost")
        exr, png = folder / (stem + ".exr"), folder / (stem + ".png")
        rgb = read_rgb(exr, inputs["camera"]["resolution_px"])
        Image.fromarray(display(rgb)).save(png)
        luma = rgb @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float64)
        ref = references.setdefault(group["id"], luma)
        mae = float(np.abs(luma - ref).mean())
        require(ref.mean() > 0, "no reference illumination")
        frames.append(dict(stem=stem, seed=seed, split=group["split"], light=group["id"],
                           seconds=run["seconds"], exr_sha256=sha256(exr), png_sha256=sha256(png),
                           bytes=exr.stat().st_size + png.stat().st_size,
                           mean_linear_y=float(luma.mean()), p99_linear_y=float(np.percentile(luma, 99)),
                           reference_seed=inputs["repeat_seeds"][0], mae_y=mae,
                           relative_l1_y=mae / float(ref.mean())))
    return frames


def verify_source(data, case, root):
    require(case["gate"] == "diagnostic_only" and case["actual_status"] == "observed",
            "need observed neutral case")
    recipe = cpu.recipe_for(data, case)
    require(hashlib.sha256(recipe).hexdigest() == case["recipe_sha256"], "recipe drift")
    package = root / case["id"] / "package"
    metrics = cpu.checked_package(data, case, json.loads(recipe), package)
    require(metrics["files_sha256"] == case["metrics"]["files_sha256"], "CPU package changed")
    return package


def render(data, case, args):
    folder = args.out / case["id"]
    folder.mkdir()
    result = {k: case[k] for k in cpu.CASE_FIELDS}
    result.update(actual_status="failed", frames=[])
    start = time.monotonic()
    stage = "cpu_package"
    try:
        package = verify_source(data, case, args.cpu_report.parent)
        result["input_sha256"] = {p.relative_to(package).as_posix(): sha256(p)
                                  for p in sorted(package.rglob("*")) if p.is_file()}
        command = [str(args.blender), "-b", "--factory-startup", "--disable-autoexec",
                   "--python-exit-code", "1", "--python", str(WORKER), "--",
                   str(package), str(folder), case["body"], str(args.spp)]
        stage = "blender"
        result["command"] = command
        with (folder / "blender.log").open("xb") as log:
            subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True,
                           timeout=args.timeout, cwd=cpu.ROOT)
        stage = "frame_validation"
        result["frames"] = measure(folder, data["inputs"], case["body"], args.spp)
        result["actual_status"] = "observed"
    except Exception as error:
        result["failure"] = dict(stage="timeout" if isinstance(error, subprocess.TimeoutExpired)
                                 else stage, reason=str(error))
    result["elapsed_seconds"] = time.monotonic() - start
    return result


def run(args):
    data = contract.load()
    contract.validate(data)
    receipt = load_json(args.cpu_report)
    cpu.validate_report(receipt, data)
    require(receipt["backends"]["cli_cpu"]["actual_status"] == "executed",
            "need a successful CPU run including the original Asset V1 gate")
    args.out.mkdir(parents=True, exist_ok=False)
    cases = [render(data, c, args) for c in receipt["cases"] if c["gate"] == "diagnostic_only"]
    samples = {}
    for name, sample in data["samples"].items():
        selected = [c for c in cases if c["sample"] == name]
        status = "unsupported" if not selected else (
            "observed" if all(c["actual_status"] == "observed" for c in selected) else "failed")
        samples[name] = dict(expected_status=sample["expected_status"],
                             actual_status=dict(blender_bind=status, posed="not_run",
                                                studio_required_device="not_run", unreal="not_run",
                                                physical="uncalibrated", anatomical_roi="not_run"),
                             planned_frames=receipt["samples"][name]["planned_frames_per_host"],
                             observed_frames=sum(len(c["frames"]) for c in selected))
    report = dict(schema="reachin.hosiery-blender-bind.v1", input_lock_sha256=contract.V1_SHA256,
                  cpu_report_sha256=sha256(args.cpu_report), worker_sha256=sha256(WORKER),
                  backend="Blender 5.3.0 Cycles CPU", spp=args.spp,
                  metric_domain="full_frame_linear_Rec709_including_body_and_background",
                  samples=samples, cases=cases)
    write_json(args.out / "report.json", report)
    for c in cases:
        print(c["id"], c["actual_status"], len(c["frames"]), c.get("failure", ""))
    return int(any(c["actual_status"] == "failed" for c in cases))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("cpu-report", "blender", "out"):
        parser.add_argument("--" + name, type=lambda x: Path(x).resolve(),
                            required=True)
    parser.add_argument("--spp", type=int, default=16)
    parser.add_argument("--timeout", type=int, default=600)
    args = parser.parse_args()
    if not (1 <= args.spp <= 4096 and 1 <= args.timeout <= 3600):
        parser.error("invalid samples or timeout")
    raise SystemExit(run(args))
