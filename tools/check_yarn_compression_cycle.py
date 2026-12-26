"""Compare the fixed 84-row SCY compression coupon across supported hosts.

The tolerance covers printed decimal rounding from the independently observed
Windows/Linux replay, not material calibration. Only cover_joint allows one
sample per equal-mass cover filament (4096 rays per filament), plus the two
8-decimal output roundings. All other visibility observables are exact.
"""
import argparse
import csv
from decimal import Decimal
from itertools import product
from pathlib import Path

FIELDS = (
    "F", "loop_mm", "refinement", "stage", "stretch", "compression", "pull_mm",
    "slip_mm", "ratio", "fill", "overlap_mm", "plate_mm", "reorder_rms_mm",
    "volume_mm3", "volume_rel_error", "tilt_deg", "core_joint", "cover_joint", "hole",
)
STAGES = ("rest", "low", "high", "stretch", "pull", "return", "unload")
KEYS = set(product(("7", "24"), ("0", "1.8"), ("1", "2", "4"), STAGES))
TOLERANCES = {
    "ratio": Decimal("1e-8"), "fill": Decimal("1e-8"),
    "reorder_rms_mm": Decimal("1e-9"), "tilt_deg": Decimal("2e-6"),
    "volume_rel_error": Decimal("4.441e-16"),
}


def read_cycle(path: Path):
    with path.open(encoding="utf-8", newline="") as stream:
        reader = csv.DictReader(stream)
        if tuple(reader.fieldnames or ()) != FIELDS:
            raise ValueError("unexpected cycle CSV columns")
        rows = {}
        for row in reader:
            if set(row) != set(FIELDS) or any(v is None or v == "" for v in row.values()):
                raise ValueError("incomplete or extra cycle CSV columns")
            key = tuple(row[k] for k in FIELDS[:4])
            if key not in KEYS or key in rows:
                raise ValueError(f"unexpected or duplicate cycle key: {key}")
            values = {k: Decimal(row[k]) for k in FIELDS[4:]}
            if not all(v.is_finite() for v in values.values()):
                raise ValueError(f"nonfinite cycle row: {key}")
            if not (values["ratio"] >= 1 and 0 < values["fill"] <= 1
                    and values["volume_mm3"] > 0
                    and 0 <= values["volume_rel_error"] <= Decimal("1e-9")
                    and abs(values["slip_mm"]) <= 1
                    and 0 <= values["reorder_rms_mm"]
                    and 0 <= values["tilt_deg"] <= 90
                    and all(0 <= values[k] <= Decimal("1e-4") for k in ("overlap_mm", "plate_mm"))
                    and all(0 <= values[k] <= 1 for k in ("core_joint", "cover_joint", "hole"))):
                raise ValueError(f"invalid compression/visibility invariants: {key}")
            rows[key] = values
    if not rows.keys() == KEYS:
        raise ValueError(f"expected 84 unique cycle rows, found {len(rows)}")
    return rows


def compare(reference: Path, actual: Path):
    before, after = read_cycle(reference), read_cycle(actual)
    maxima = {k: Decimal(0) for k in FIELDS[4:]}
    for key in sorted(KEYS):
        for col in FIELDS[4:]:
            delta = abs(before[key][col] - after[key][col])
            tolerance = (Decimal(1) / (int(key[0]) * 4096) + Decimal("1e-8")
                         if col == "cover_joint" else TOLERANCES.get(col, Decimal(0)))
            if delta > tolerance:
                raise ValueError(f"{key} {col}: difference {delta} exceeds {tolerance}")
            maxima[col] = max(maxima[col], delta)
    return maxima


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("actual", type=Path)
    args = parser.parse_args()
    maxima = compare(args.reference, args.actual)
    print("84 unique compression rows; maximum absolute differences:")
    for col, value in maxima.items():
        print(f"{col}: {value}")


if __name__ == "__main__":
    main()
