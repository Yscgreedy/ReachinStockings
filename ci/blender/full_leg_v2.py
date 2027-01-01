"""Run the production full-leg harness once and replay in a clean Blender process."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
CAPTURE = ROOT / "plugins/blender/test_full_leg_strain_optics_addon.py"
REPLAY = ROOT / "tools/replay_blender53_full_leg_strain.py"
SEEDS = [251021, 251022]


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def marker(log, name):
    records = [line.removeprefix(name + " ") for line in log.splitlines() if line.startswith(name + " ")]
    require(len(records) == 1, f"expected one {name} marker")
    return json.loads(records[0])


def host(script, args, log, name):
    with tempfile.TemporaryDirectory() as home:
        scripts = Path(home) / "scripts"
        scripts.mkdir()
        env = dict(os.environ, BLENDER_USER_RESOURCES=home, BLENDER_USER_CONFIG=str(Path(home) / "config"),
                   BLENDER_USER_SCRIPTS=str(scripts), REACHIN_FULL_LEG_CLOSURE_ISOLATION="1")
        with log.open("xb") as output:
            result = subprocess.run(["blender", "--background", "--factory-startup", "--threads", "2",
                                     "--python-exit-code", "1", "--python", script, "--", *args],
                                    cwd=ROOT, env=env, stdout=output, stderr=subprocess.STDOUT)
        text = log.read_text(errors="replace")
        if result.returncode:
            print(text[-4000:], flush=True)
            result.check_returncode()
        summary = marker(text, name)
        print(name, json.dumps(summary), flush=True)
        return summary


def check_faces(report, receipt, pin, face_count):
    require(report["schema"] == "reachin-strain-face-response.v1" and report["receipt_sha256"] == pin
            and report["seeds"] == SEEDS and report["states"] == ["legacy", "refreshed"],
            "face report does not match capture")
    expected = {(camera, row["region"], row["view"]): row["pixels"]
                for camera, view in receipt["camera_views"].items() for row in view["regions"]}
    require(len(expected) == len(report["cohorts"]) == 15, "incomplete face cohorts")
    observed = set()
    for row in report["cohorts"]:
        key = (row["camera"], row["region"], row["band"])
        faces = row["faces"]
        excluded = row["fallback_excluded"]
        require(key in expected and expected.pop(key) == row["usable_pixels"]
                == excluded + sum(f["pixels"] for f in faces) and excluded >= 0,
                f"face pixel accounting mismatch for {key}")
        require(len({f["source_face"] for f in faces}) == len(faces)
                and all(0 <= f["source_face"] < face_count and f["pixels"] > 0 for f in faces),
                f"invalid face identity for {key}")
        require(row["status"] == ("observed" if faces else "unobservable"), "incorrect observability")
        if faces:
            observed.add(row["region"])
    require(len(observed) >= 2, "fewer than two observable regions")


def run(build, out):
    bridge = (build / "examples/blender_native_stockings").resolve(strict=True)
    lib = (build / "libreachin_ffi.so").resolve(strict=True)
    out = out.resolve()
    out.mkdir()
    evidence = out / "evidence"
    faces = out / "face-response.json"
    captured = host(CAPTURE, [bridge, evidence, lib], out / "capture.log", "BLENDER53_FULL_LEG_STRAIN_PASS")
    pin = captured["receipt_sha256"]
    path = evidence / "full_leg_strain_receipt.json"
    require(digest(path) == pin, "receipt differs from capture log")
    receipt = json.loads(path.read_bytes())
    require(receipt["schema"] == "reachin-blender-full-leg-strain.v2"
            and receipt["base_commit"] == subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
            and receipt["bridge_sha256"] == digest(bridge) and receipt["ffi_sha256"] == digest(lib)
            and receipt["harness_sha256"] == digest(CAPTURE), "capture source or build mismatch")
    replayed = host(REPLAY, ["--evidence", evidence, "--receipt-sha256", pin, "--face-report", faces],
                    out / "replay.log", "BLENDER53_FULL_LEG_STRAIN_REPLAY_PASS")
    require(replayed["closure_isolation"] is True and replayed["receipt_sha256"] == pin
            and replayed["cohorts"] == captured["cohorts"] == 15
            and replayed["pixels"] == captured["cohort_pixels"], "replay summary mismatch")
    check_faces(json.loads(faces.read_bytes()), receipt, pin, captured["faces"])
    print("FULL_LEG_V2_FACE_REPORT", pin, digest(faces), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("release", type=Path)
    parser.add_argument("output", type=Path, help="new directory outside the release tree")
    options = parser.parse_args()
    run(options.release, options.output)
