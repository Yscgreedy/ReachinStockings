"""Exercise the Release CLI, deriving inputs from the original coupon replay."""

import csv
import subprocess
import sys
from pathlib import Path

CARGO = ["cargo", "run", "--quiet", "--locked", "--release", "-p", "reachin-textile",
         "--example", "inverse_coupon", "--"]
HEADER = "synthetic_fixture,split,channel,view_deg,light_deg,value"
MAX_MEASUREMENT_BYTES = 8 * 1024
KEYS = [
    ("train,transmission,0,na", "normal_t"),
    ("train,directional,-30,30", "peak"),
    ("train,directional,-20,30", "shoulder"),
    ("holdout,transmission,75,na", "holdout_t"),
    ("holdout,directional,-55,50", "holdout_relit"),
]


def rows(path):
    with path.open() as stream:
        return list(csv.DictReader(stream))


def check(root):
    root.mkdir()
    replay = root / "replay"
    subprocess.run([*CARGO, replay], check=True)
    reference = {row["recipe"]: row for row in rows(replay / "observations.csv")}

    def fit(label, data, error=None, status="unique_nominal_replay", raw=None):
        path = root / (label + ".csv")
        out = root / label
        if raw is None:
            path.write_text("\n".join([HEADER, *data]) + "\n")
        else:
            path.write_bytes(raw)
        result = subprocess.run([*CARGO, "--fit", path, out], capture_output=True, text=True)
        print(label, result.stdout.strip(), result.stderr.strip(), flush=True)
        if error:
            assert result.returncode and error in result.stderr and not out.exists()
            return
        if status.startswith("reject_"):
            assert result.returncode and status in result.stderr
        else:
            result.check_returncode()
        assert f"status={status}" in result.stdout.splitlines()
        assert "confidence_interval=unavailable" in result.stdout.splitlines()
        assert (out / "input.csv").read_bytes() == path.read_bytes()
        assert result.stdout == (out / "summary.txt").read_text()
        ranking = rows(out / "ranking.csv")
        assert len(ranking) == len(set(r["recipe"] for r in ranking)) == 9
        assert len(rows(out / "residuals.csv")) == 9 * len(data)
        for row in ranking:
            assert (out / row["recipe"]).read_bytes() == (replay / row["recipe"]).read_bytes()
        return ranking

    for name, winner in [("charcoal", 7), ("mist", 4)]:
        ref = reference[f"{name}-reference.rsk.json"]
        data = [f"{name},{key},{ref[field]}" for key, field in KEYS]
        joint = fit(name, data)
        assert joint[0]["recipe"] == f"{name}-{winner}.rsk.json"
        assert joint[0]["train_loss"] == joint[0]["holdout_loss"] == "0"
        assert float(joint[1]["train_loss"]) > 0
        if name != "mist":
            continue
        # Pad a valid numeric field with leading zeros: the exact f32 reading
        # and every other field are unchanged, including at the byte limit.
        raw = ("\n".join([HEADER, *data]) + "\n").encode("utf-8")
        prefix = b"mist,train,transmission,0,na,"
        assert raw.count(prefix) == 1
        padding = MAX_MEASUREMENT_BYTES - len(raw)
        assert padding > 0
        at_limit = raw.replace(prefix, prefix + b"0" * padding, 1)
        over_limit = raw.replace(prefix, prefix + b"0" * (padding + 1), 1)
        assert len(at_limit) == MAX_MEASUREMENT_BYTES
        assert len(over_limit) == MAX_MEASUREMENT_BYTES + 1
        assert fit("byte_limit_exact", data, raw=at_limit) == joint
        fit("byte_limit_exceeded", data, "exceeds 8192-byte limit", raw=over_limit)
        fit("invalid_utf8", data, "not valid UTF-8", raw=raw + b"\xff")

        # Valid input may not overwrite an existing directory or file.
        existing_dir = root / "existing_dir"
        existing_dir.mkdir()
        sentinel = existing_dir / "sentinel"
        existing_file = root / "existing_file"
        sentinel.write_bytes(b"unrelated directory content")
        existing_file.write_bytes(b"unrelated file content")
        for dest in [existing_dir, existing_file]:
            result = subprocess.run([*CARGO, "--fit", root / "mist.csv", dest],
                                    capture_output=True, text=True)
            assert result.returncode
        assert set(existing_dir.iterdir()) == {sentinel}
        assert sentinel.read_bytes() == b"unrelated directory content"
        assert existing_file.read_bytes() == b"unrelated file content"
        # A non-reference candidate with both angular roles swapped must also recover.
        alt = reference["mist-2.rsk.json"]
        swapped = []
        for key, field in KEYS:
            split, probe = key.split(",", 1)
            role = "holdout" if split == "train" else "train"
            swapped.append(f"mist,{role},{probe},{alt[field]}")
        other = fit("swapped", swapped[::-1])
        assert other[0]["recipe"] == "mist-2.rsk.json"
        assert other[0]["train_loss"] == other[0]["holdout_loss"] == "0"
        weak = fit("weak", [data[0], *data[3:]], status="ambiguous")
        assert [r["roughness_override"] for r in weak if r["best_tie"] == "true"] == ["0.2", "auto", "0.75"]
        assert "unresolved_on_grid=specular_roughness_override" in (root / "weak/summary.txt").read_text()
        assert float(weak[0]["holdout_loss"]) > 0 and weak[1]["holdout_loss"] == "0"
        changed = fit("held", [*data[:-1], "mist,holdout,directional,-55,50,0"],
                      status="reject_holdout_mismatch")
        assert [(r["recipe"], r["train_loss"]) for r in changed] == [(r["recipe"], r["train_loss"]) for r in joint]
        assert abs(float(changed[0]["holdout_loss"]) - float(ref["holdout_relit"])) < 1e-7
        conflict = fit("inconsistent", ["mist,train,transmission,0,na,1", *data[1:]],
                       status="reject_no_exact_train_match")
        assert float(conflict[0]["train_loss"]) > 0
        # Each reading is on the grid, but these readings come from different recipes.
        fit("crossed", [f"mist,train,transmission,0,na,{alt['normal_t']}", *data[1:]],
            status="reject_no_exact_train_match")
        fit("duplicate", [*data, "mist,holdout,transmission,0,na,0"], "duplicate probe")
        fit("mixed", [data[0], data[4].replace("mist", "charcoal")], "mixed fixture")
        fit("missing", [data[0], "mist,holdout,directional,-55,50,"], "invalid value")
        fit("missing_split", data[:3], "need both")
        fit("nonfinite", [data[0], "mist,holdout,directional,-55,50,NaN"], "outside channel range")
        fit("range", [data[0], "mist,holdout,transmission,75,na,1.2"], "outside channel range")
        fit("angle", [data[0], "mist,holdout,directional,-55,51,0"], "unsupported channel")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("run without Python optimization")
    check(Path(sys.argv[1]))
