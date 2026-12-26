"""Check the #231 input freeze. No solver, renderer or measured data required."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "validation/hosiery-v1/samples.json"
# Lock exact input values (including scene parameters), independent of JSON layout.
V1_SHA256 = "e767dd607409c39ea5e6d46eb0f99f3a60d9fa00372422229b48dd0a93b9a9c4"
BODIES = ["cc0_female_standard", "cc0_female_athletic"]
CYCLES = {
    "white_rib": ("cuff_height_mm", ["fitted", "lower", "stack", "raise", "restore"]),
    "terry_sport": ("insole_lift_mm", ["fitted", "load", "peak", "release", "unload"]),
}


def unique_fields(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate field {key}")
        result[key] = value
    return result


def load():
    return json.loads(MANIFEST.read_bytes(), object_pairs_hook=unique_fields)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_scene(inputs):
    require(inputs["source"] == "synthetic", "scene source must be synthetic")
    require(inputs["bodies"] == BODIES, "expected standard and athletic CC0 bodies")
    poses = inputs["poses"]
    require(poses["bind"] == "neutral_target" and poses["posed"] != poses["bind"],
            "bind and posed inputs must stay separate")
    groups = inputs["lighting"]["groups"]
    require(len(groups) == 2 and {g["split"] for g in groups} == {"development", "holdout"},
            "reserve one complete lighting group")
    require(len({g["id"] for g in groups}) == len({tuple(g["position_m"]) for g in groups}) == 2,
            "lighting group leaks across splits")
    require(all(set(g) == {"id", "position_m", "split"} for g in groups),
            "repeat seeds must be shared, never split within a lighting group")
    require(len(inputs["repeat_seeds"]) == len(set(inputs["repeat_seeds"])) == 3,
            "three distinct repeat seeds required")


def check_sample(name, sample):
    require(sample["source"] == "nominal", f"{name}: only nominal products allowed")
    rest = sample["rest_mm"]
    states = sample["states"]
    status = sample["expected_status"]
    targets = ["product", "state", "geometry", "optics"]
    require(status["physical"] == "uncalibrated" and status["host"] == "not_run",
            f"{name}: no physical or host results in V1")
    if name in CYCLES:
        require(not {"recipe", "patch"} & sample.keys(), f"{name}: no legacy fallback")
        require(all(status[k] == "unsupported" for k in targets),
                f"{name}: unsupported capabilities cannot claim success")
        require(set(rest) == {"length", "circumference", "foot", "cuff"},
                f"{name}: missing rest dimensions in mm")
        fabric = sample["fabric"]
        yarns = [fabric["ground"], fabric["plating" if name == "white_rib" else "pile"]]
        units = ["tex", "dtex" if name == "white_rib" else "tex"]
        control, ids = CYCLES[name]
        require([s["id"] for s in states] == ids, f"{name}: incomplete cycle")
        require([s["t_s"] for s in states] == list(range(5)), f"{name}: incorrect times")
        values = [s[control] for s in states]
        require(values == values[::-1] and (
            values[0] > values[1] > values[2] if name == "white_rib"
            else values[0] < sample["shoe"]["initial_gap_mm"] < values[1] < values[2]
        ), f"{name}: incorrect loading or recovery")
    else:
        require(sample["recipe"] == "black" and states == [{"t_s": 0, "id": "fitted"}],
                f"{name}: invalid base recipe or fitted state")
        require(rest == {"length": 600, "circumference": 240}, f"{name}: rest dimensions")
        if name == "black_20d":
            require("patch" not in sample, "black_20d: keep #60 unchanged")
            return
        patch = sample["patch"]
        require(patch["textile"]["denier"] == 100, "expected nominal 100D")
        yarns = patch["industrial"]["components"]
        units = ["D", "D"]
    require([y["unit"] for y in yarns] == units, f"{name}: invalid linear density unit")


def validate(data, root=ROOT):
    try:
        require(data["schema"] == "reachin.hosiery-samples.v1", "unsupported samples schema")
        require(set(data["samples"]) == {"black_20d", "opaque_100d", *CYCLES},
                "expected exactly four samples")
        check_scene(data["inputs"])
        for name, sample in data["samples"].items():
            check_sample(name, sample)
    except KeyError as exc:
        raise ValueError(f"missing required field {exc}") from exc

    canonical = json.dumps(data, sort_keys=True, separators=(",", ":"), allow_nan=False)
    require(hashlib.sha256(canonical.encode()).hexdigest() == V1_SHA256,
            "V1 input drift: review changed fields and version the fixture separately")
    for name, asset in data["assets"].items():
        path = root / asset["path"]
        require(path.is_file(), f"{name}: missing asset {path}")
        require(hashlib.sha256(path.read_bytes()).hexdigest() == asset["sha256"],
                f"{name}: SHA-256 mismatch at {path}")


if __name__ == "__main__":
    try:
        validate(load())
    except (KeyError, TypeError, OSError, ValueError) as error:
        raise SystemExit(f"Invalid hosiery inputs: {error}") from error
    print("Verified four frozen sample inputs and asset hashes. No solver or host runs.")
