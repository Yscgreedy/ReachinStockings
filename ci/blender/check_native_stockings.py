"""Require the full ordered Blender reference pair receipt, even on exit zero."""
import json
from pathlib import Path
import re
import sys

CASES = ("neutral", "odd slot 71", "odd slot 258", "combined", "reopened", "shape", "return")
MESHES = {"left": (594, 417, 417), "right": (593, 426, 426)}
PASS = "Blender native stockings PASS"


def verify(lines):
    records = [line for line in lines if line.startswith(("STOCKINGS", PASS))]
    if not records or records.pop() != PASS or len(records) != 42:
        raise ValueError("expected 42 native stockings readbacks followed by exactly one PASS")
    expected = [(case, side, lod, count) for case in CASES
                for side, counts in MESHES.items() for lod, count in enumerate(counts)]
    digests = set()
    for line, key in zip(records, expected, strict=True):
        prefix, _, payload = line.partition(" ")
        row = json.loads(payload)
        if (prefix != "STOCKINGS" or type(row["lod"]) is not int or type(row["vertices"]) is not int
                or (row["case"], row["side"], row["lod"], row["vertices"]) != key):
            raise ValueError(f"missing or out of order: {key}")
        if not (type(row["residual_m"]) in (int, float) and type(row["norm"]) in (int, float)
                and 0 <= row["residual_m"] <= 1e-5 and 0 <= row["norm"] <= 1e-6
                and re.fullmatch("[0-9a-f]{64}", row["digest"])):
            raise ValueError(f"invalid native stockings readback: {key}")
        digests.add(row["digest"])
    if len(digests) != 1:
        raise ValueError("source rig changed")


if __name__ == "__main__":
    verify(Path(sys.argv[1]).read_text().splitlines())
    print("Verified 42/42 Blender native stockings readbacks")
