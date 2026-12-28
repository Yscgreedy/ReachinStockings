"""Validate the complete stdout of the Release joint_lod example."""

from decimal import Decimal
from pathlib import Path
import re
import sys

DURATION = r"[0-9]+(?:\.[0-9]+)?(?:ns|µs|ms|s)"
ROW = re.compile(
    r"res=([12]) p95=([01]\.[0-9]{7}) jump=([01]\.[0-9]{7}) "
    r"beat_ref=([01]\.[0-9]{7}) beat_lod=([01]\.[0-9]{7}) "
    r"worst_beat_budget=([01]\.[0-9]{5}) refine_ok=(0|[1-9][0-9]?)/33 "
    r"unconverged_mask=0x(0|[1-9a-f][0-9a-f]{0,8}) "
    r"refine_max_error=(?:None|Some\(([01]\.[0-9]{7})\)) "
    r"ns_per_line=[1-9][0-9]* logical_bytes_per_line=16384"
)
LIMIT = Decimal("0.02")


def check_row(line, resolution):
    match = ROW.fullmatch(line)
    if not match or int(match[1]) != resolution:
        raise ValueError(f"missing or malformed resolution {resolution} row: {line!r}")
    p95, jump, ref, lod, budget = map(Decimal, match.groups()[1:6])
    if max(p95, jump) > LIMIT or budget > 1:
        raise ValueError("linear, temporal or per-frame beat budget exceeded")
    if ref <= Decimal("0.01") or abs(ref - lod) * 10 > ref:
        raise ValueError("weak reference or peak beat error above 10%")
    count, mask = int(match[7]), int(match[8], 16)
    if mask >> 33 or count + mask.bit_count() != 33:
        raise ValueError("invalid 33-frame refinement count or mask")
    error = match[9]
    if bool(count) != (error is not None) or (error and Decimal(error) > LIMIT):
        raise ValueError("missing, spurious or excessive refinement error")
    return count


def validate(output):
    lines = iter(output.splitlines())

    def expect(pattern):
        line = next(lines, None)
        if line is None or not re.fullmatch(pattern, line):
            raise ValueError(f"expected {pattern!r}, got {line!r}")

    def scene(pattern, slope, gap):
        label = f"Scene {{ pattern: {pattern}, slope: {slope}.0, gap: 0.{gap} }}"
        expect(re.escape(label) + f" build={DURATION} payload_bytes=31506448")

    total = 0
    for pattern in ("Net", "Knit"):
        for slope in (0, 4):
            scene(pattern, slope, 1)
            accepted = sum(check_row(next(lines, ""), r) for r in (1, 2))
            if not accepted:
                raise ValueError(f"no accepted probes for {pattern}, slope {slope}")
            total += accepted
        scene(pattern, 0, 1)
        expect("A/B/A bitwise replay 4224 samples")
    scene("Single", 4, 0)
    scene("Net", 4, 0)
    expect("single, zero gap and unsupported guards passed; CPU only elapsed=" + DURATION)
    if next(lines, None) is not None:
        raise ValueError("unexpected output after final marker")
    return total


if __name__ == "__main__":
    try:
        accepted = validate(Path(sys.argv[1]).read_text(encoding="utf-8"))
    except ValueError as exc:
        sys.exit(f"joint_lod rejected: {exc}")
    print(f"Verified eight CPU sweeps and both replays, refine accepted {accepted}/264")
