"""Combine three profile receipts emitted in a single isolated capture directory."""
import argparse
import hashlib
import json
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("capture_dir", type=Path)
a = p.parse_args()
combined = {"schema": "reachin-ue-shadow-sort-v1", "capture": "SCS_SceneColorHDR", "profiles": {}, "frames": []}
for name, pair in (("base", (1, 2)), ("novsm", (0, 2)), ("noaa", (1, 0))):
    d = json.loads((a.capture_dir / f"{name}.json").read_text(encoding="utf-8-sig"))
    if any(d.get(key) != combined[key] for key in ("schema", "capture")) or set(d["profiles"]) != {name}:
        p.error(f"{name}: invalid worker receipt")
    profile = d["profiles"][name]
    if (profile["vsm"], profile["aa"]) != pair or any(r["profile"] != name for r in d["frames"]):
        p.error(f"{name}: profile CVar/frame mismatch")
    index = json.loads((a.capture_dir / f"{name}-automation" / "index.json").read_text(encoding="utf-8-sig"))
    tests = [t for t in index["tests"] if t["fullTestPath"] == "ReachinStockings.Lookdev.ShadowSort101"]
    devices = index["devices"]
    # The automation report is an independent native receipt, not a command-line guess.
    actual = [d for d in devices if d.get("gPU", "").strip().casefold() == profile.get("adapter_name", "").strip().casefold()
              and d.get("renderMode") == "D3D12_SM6"]
    if (len(tests) != 1 or tests[0]["state"] != "Success" or tests[0]["errors"] != 0 or len(actual) != 1
        or profile.get("inputs_sha256") != hashlib.sha256((a.capture_dir / "run-inputs.json").read_bytes()).hexdigest()):
        p.error(f"{name}: missing native receipt or input identity mismatch")
    combined["profiles"][name] = profile
    combined["frames"].extend(d["frames"])
with (a.capture_dir / "ledger.json").open("x", encoding="utf-8") as f:
    json.dump(combined, f, indent=2)
