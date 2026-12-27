"""Check the pinned Blender source probe's stdout independently of its exit status."""
import json
import math
from pathlib import Path
import re
import sys

CASES = "two-neutral two-bone neutral shape knee ankle opposite return reopen".split()
PASS = "Blender native source PASS"


def verify(lines):
    records = [line for line in lines if line.startswith(("NATIVE_SOURCE", PASS))]
    if len(records) != len(CASES) + 1 or records[-1] != PASS:
        raise ValueError("expected nine readbacks followed by exactly one PASS")
    digests = set()
    for index, case in enumerate(CASES):
        prefix, _, payload = records[index].partition(" ")
        row = json.loads(payload)
        if prefix != "NATIVE_SOURCE" or row["case"] != case:
            raise ValueError(f"missing or out of order: {case}")
        if not re.fullmatch("[a-f0-9]{64}", row["digest"]):
            raise ValueError(f"invalid rig digest: {case}")
        if index in (0, 2):
            digest = row["digest"]
            digests.add(digest)
        if digest != row["digest"]:
            raise ValueError(f"source changed: {case}")
        count = 3 if index < 2 else 6
        for points in (row["source"], row["actual"]):
            if len(points) != count or any(len(p) != 3 or not all(map(math.isfinite, p)) for p in points):
                raise ValueError(f"invalid vertex data: {case}")
        error = max(map(math.dist, row["source"], row["actual"]))
        if not (error <= 1e-5 and math.isclose(error, row["depsgraph_m"], abs_tol=1e-15)
                and 0 <= row["norm"] <= 1e-6 and 0 <= row["f32_store_m"] < math.inf):
            raise ValueError(f"readback failed: {case}")
    if len(digests) != 2:
        raise ValueError("expected two distinct fixtures")


if __name__ == "__main__":
    verify(Path(sys.argv[1]).read_text().splitlines())
