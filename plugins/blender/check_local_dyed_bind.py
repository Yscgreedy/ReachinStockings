"""Validate both Blender processes independently, including zero-exit skips."""
import json
from pathlib import Path
import sys

REJECT = "DYED_NATIVE_REJECT"
READ = "LOCAL_BIND"
CREATE = "PLACED_DYED_CREATED"
COLD = "PLACED_DYED_COLD_PASS"
REASONS = ("exact neutral Standard reference", "expected neutral placement",
           "invalid binding manifest", "stale body_world", "stale arm_world",
           "document SHA-256 mismatch", "selected side mismatch", "placed graph fault")


def verify(lines, cold):
    rows = [line for line in lines if line.startswith((REJECT, READ, CREATE, COLD))]
    reasons = [] if cold else [f"{REJECT} {reason}" for reason in REASONS]
    if len(rows) != len(reasons) + 5 or rows[:len(reasons)] != reasons:
        raise ValueError("missing or duplicate placement checks")
    cases = ("cold", "return") if cold else ("neutral", "flex")
    expected = [(case, side, count) for case in cases for side, count in (("left", 594), ("right", 593))]
    for line, key in zip(rows[-5:-1], expected, strict=True):
        prefix, _, data = line.partition(" ")
        row = json.loads(data)
        if (prefix != READ or (row["case"], row["side"], row["vertices"]) != key
                or row["corners"] != 3117 or type(row["error_m"]) not in (int, float)
                or type(row["norm"]) not in (int, float)
                or not (0 <= row["error_m"] <= 1e-5 and 0 <= row["norm"] <= 1e-6)):
            raise ValueError(f"bad placement readback {key}")
    marker, _, data = rows[-1].partition(" ")
    if marker != (COLD if cold else CREATE):
        raise ValueError("missing final placement receipt")
    result = json.loads(data)
    if cold:
        if type(result) not in (int, float) or not 0 <= result <= 1e-6:
            raise ValueError("cold render drift")
    elif not (type(result["changed_pixels"]) is int and 30 < result["changed_pixels"] <= 120*152
              and type(result["max_linear_rgb"]) in (int, float)
              and 0.01 < result["max_linear_rgb"] < float("inf")):
        raise ValueError("missing visible dye response")


if __name__ == "__main__":
    for path, cold in zip(sys.argv[1:], (False, True), strict=True):
        verify(Path(path).read_text().splitlines(), cold)
    print("Verified placed dye: 8 rejections, 8 readbacks, visible dye and cold reopen")
