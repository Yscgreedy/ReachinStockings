"""Combine profile receipts emitted in a single isolated capture directory."""
import argparse
import hashlib
import json
from pathlib import Path


def load_verified_receipts(capture_dir, profiles):
    """Read actual worker receipts plus independent successful automation reports."""
    combined = {"schema": "reachin-ue-shadow-sort-v1", "capture": "SCS_SceneColorHDR", "profiles": {}, "frames": []}
    for name, pair in profiles:
        d = json.loads((capture_dir / f"{name}.json").read_bytes())
        if any(d.get(key) != combined[key] for key in ("schema", "capture")) or set(d["profiles"]) != {name}:
            raise ValueError(f"{name}: invalid worker receipt")
        profile = d["profiles"][name]
        if (profile["vsm"], profile["aa"]) != pair or any(r["profile"] != name for r in d["frames"]):
            raise ValueError(f"{name}: profile CVar/frame mismatch")
        index = json.loads((capture_dir / f"{name}-automation" / "index.json").read_bytes())
        tests = [t for t in index["tests"] if t["fullTestPath"] == "ReachinStockings.Lookdev.ShadowSort101"]
        devices = index["devices"]
        # The automation report is an independent native receipt, not a command-line guess.
        actual = [d for d in devices if d.get("gPU", "").strip().casefold() == profile.get("adapter_name", "").strip().casefold()
                  and d.get("renderMode") == "D3D12_SM6"]
        if (len(tests) != 1 or tests[0]["state"] != "Success" or tests[0]["errors"] != 0 or len(actual) != 1
            or profile.get("inputs_sha256") != hashlib.sha256((capture_dir / "run-inputs.json").read_bytes()).hexdigest()):
            raise ValueError(f"{name}: missing native receipt or input identity mismatch")
        combined["profiles"][name] = profile
        combined["frames"].extend(d["frames"])
    return combined


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture_dir", type=Path)
    parser.add_argument("--base-only", action="store_true",
                        help="Combine only the actual baseline receipt; not the full profile matrix.")
    args = parser.parse_args()
    profiles = (("base", (1, 2)),) if args.base_only else (("base", (1, 2)), ("novsm", (0, 2)), ("noaa", (1, 0)))
    try:
        combined = load_verified_receipts(args.capture_dir, profiles)
        with (args.capture_dir / "ledger.json").open("x", encoding="utf-8") as f:
            json.dump(combined, f, indent=2)
    except (OSError, ValueError, KeyError, TypeError) as e:
        parser.error(str(e))


if __name__ == "__main__":
    main()
