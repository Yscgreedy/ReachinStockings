"""Independent #204 finite-path oracle, no Rust/host required.

Enumerate each reflected path with explicit powers and fsum, and compare to
the geometric series. This probes the reference mathematics, not a substitute
for executing the Rust integration test.
"""
from __future__ import annotations

import json
from decimal import Decimal, localcontext
import math
import struct
from itertools import accumulate

COUNT = 10_000
MASK = (1 << 64) - 1
CLEAR = (1.0, 0.0)


class Rng:
    def __init__(self, state):
        self.state = state

    def unit(self):
        self.state = (self.state * 6364136223846793005 + 1442695040888963407) & MASK
        return (self.state >> 11) / (1 << 53)


def face(rng):
    t = [rng.unit() for _ in range(3)]
    r = [(1.0 - x) * rng.unit() for x in t]
    # Match Rust's independent test radiance draws without mixing them into energy.
    for _ in range(3):
        rng.unit()
    return list(zip(t, r))


def specimen(rng):
    return rng.unit(), face(rng), face(rng)


def loss(f):
    return 1.0 - (f[0] + f[1])


def patch_terms(mass, near, returning, far, extra, near_index, enumerate_paths):
    """Terms: H, direct, bounced T, first/repeated R and loss per piece, remainder, trapped."""
    result = [0.0] * 11
    a = 3 + 3 * near_index
    b = 3 + 3 * (1 - near_index)
    result[a] = mass * near[1]
    result[a + 2] = mass * loss(near)
    injection = mass * near[0]
    rho = returning[1] * far[1]
    if rho == 1.0:
        result[10] = injection
        return result
    if enumerate_paths:
        # Independent explicit path masses, not a recurrent trace.
        first = injection
        more = math.fsum(injection * rho**j for j in range(1, extra + 1))
    else:
        first = injection
        series = 1.0 if rho == 0.0 else -math.expm1((extra + 1) * math.log(rho)) / (1.0 - rho)
        more = injection * series - first
    result[1] = first * far[0]
    result[2] = more * far[0]
    result[b] = first * far[1] * returning[0]
    result[b + 1] = more * far[1] * returning[0]
    result[b + 2] = (first + more) * loss(far)
    result[a + 2] += (first + more) * far[1] * loss(returning)
    result[9] = injection * rho ** (extra + 1)
    return result


def stack(a, b, joint, extra, channel, inward, enumeration):
    ah, af, ab = a
    bh, bf, bb = b
    cells = [(True, False, ah - joint), (False, True, bh - joint),
             (False, False, 1.0 - ah - bh + joint)]
    terms = [[joint] + [0.0] * 10]
    for ha, hb, w in cells:
        if not w:
            continue
        of, ob = (CLEAR, CLEAR) if ha else (af[channel], ab[channel])
        inf, inb = (CLEAR, CLEAR) if hb else (bf[channel], bb[channel])
        if inward:
            terms.append(patch_terms(w, of, ob, inf, extra, 0, enumeration))
        else:
            terms.append(patch_terms(w, inb, inf, ob, extra, 1, enumeration))
    return list(map(math.fsum, zip(*terms)))


def fp32(x):
    return struct.unpack("<f", struct.pack("<f", x))[0]


def extreme_radiance_oracle():
    """Separate frexp/ldexp implementation checked against decimal products."""
    def scaled(factors):
        if 0.0 in factors:
            return 0.0
        mantissa, power = 1.0, 0
        for x in factors:
            fraction, exponent = math.frexp(x)
            mantissa, adjustment = math.frexp(mantissa * fraction)
            power += exponent + adjustment
        result = math.ldexp(mantissa, power)
        if not result or not math.isfinite(result):
            raise ValueError("unrepresentable positive product")
        return result

    def exact(factors):
        with localcontext() as ctx:
            ctx.prec = 150
            value = Decimal(1)
            for factor in factors:
                value *= Decimal.from_float(factor)
            return value

    # Naive attenuation collapses even though the full scaled path is finite.
    assert (1e-200 * 1e-200) * 1e300 == 0.0
    radiance = (1.0, 1e-200, 1e-200, 1e300, 1e300)
    background = (1.0, 1e-200, 1e-200, 1e300)
    minsub = math.ldexp(1.0, -1074)
    vectors = (radiance, background, (minsub, 1e300), (minsub, 1.0))
    results = []
    for factors in vectors:
        computed, expected = scaled(factors), float(exact(factors))
        assert computed > 0.0 and math.isclose(computed, expected, rel_tol=1e-14)
        results.append(computed)
    assert scaled((0.0, 1e300, 1e300)) == 0.0
    assert all(x > 0.0 for x in background)  # unknown is not exactly blocked.
    underflow = (1e-200, 1e-200, 1.0)
    assert exact(underflow) > 0 and float(exact(underflow)) == 0.0
    try:
        scaled(underflow)
    except ValueError:
        pass
    else:
        raise AssertionError("unrepresentable positive path accepted as zero")
    return {"ordinary_underflow": 0.0, "scaled_reflection": results[0],
            "scaled_background": results[1], "subnormal_times_large": results[2],
            "minimum_positive": results[3], "exact_blocked": 0.0,
            "unknown_positive_factors": True, "final_underflow_rejected": True}


def main():
    first = patch_terms(1.0, (0.4, 0.1), (0.2, 0.6), (0.1, 0.8), 0, 0, True)
    expected = [0., .04, 0., .1, 0., .564, .064, 0., .04, .192, 0.]
    assert max(abs(x - y) for x, y in zip(first, expected)) < 1e-12
    trap = patch_terms(1., (0.5, 0.2), (0., 1.), (0., 1.), 10, 0, True)
    assert trap[10] == .5 and trap[9] == 0.0 and abs(math.fsum(trap) - 1.) < 1e-12
    almost = patch_terms(1., (.5, .2), (2e-10, 1. - 3e-10),
                         (1e-10, 1. - 2e-10), 64, 0, True)
    assert almost[10] == 0.0 and almost[9] > .49
    assert abs(math.fsum(almost) - 1.) < 1e-12

    maxima = {"energy_closure": 0., "f32_closure": 0., "closed_form": 0.}
    rng = Rng(0x204_163_0062)
    for i in range(COUNT):
        a, b = specimen(rng), specimen(rng)
        hi = min(a[0], b[0])
        lo = max(0., hi - (1. - max(a[0], b[0])))
        joint = lo + (hi - lo) * rng.unit()
        n = (0, 1, 2, 3, 8, 16, 64)[i % 7]
        for inward in (True, False):
            for k in range(3):
                summed = stack(a, b, joint, n, k, inward, True)
                formula = stack(a, b, joint, n, k, inward, False)
                assert all(math.isfinite(x) and x >= 0. for x in summed)
                maxima["energy_closure"] = max(maxima["energy_closure"], abs(math.fsum(summed) - 1.))
                maxima["closed_form"] = max(maxima["closed_form"], *(abs(x - y) for x, y in zip(summed, formula)))
                packed = list(map(fp32, summed))
                f32_total = list(accumulate(packed, lambda x, y: fp32(x + y)))[-1]
                maxima["f32_closure"] = max(maxima["f32_closure"],
                                            abs(math.fsum(packed) - 1.), abs(f32_total - 1.))
    assert maxima["energy_closure"] <= 1e-9 and maxima["closed_form"] <= 1e-9
    assert maxima["f32_closure"] <= 1e-6
    # 50% holes per specimen, two distinct spatial arrangements plus explicit
    # independent joint: same marginals, different straight-through light.
    direct = {str(j): j + (.5 - j) * (.4 + .1) + j * .4 * .1 for j in (.5, 0., .25)}
    assert direct["0.5"] > direct["0.25"] > direct["0.0"]
    print("ORDERED_WEAR_204_ORACLE_PASS", json.dumps({
        "cases": COUNT, "rgb_direction_partitions": 6 * COUNT, "max": maxima,
        "first_path_red": first, "closed_cavity_trapped": trap[10],
        "near_closed_untracked": almost[9], "joint_holes_direct_red": direct,
        "extreme_radiance": extreme_radiance_oracle(),
        "scope": "Python path-equation oracle only; execute Rust integration test separately",
    }, sort_keys=True))


if __name__ == "__main__":
    main()
