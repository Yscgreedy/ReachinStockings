"""Independent dimensional oracle for #202; not a substitute for Rust execution."""
from __future__ import annotations

import json
import math
import sys
from decimal import Decimal, localcontext

COUNT = 10_000
D = Decimal.from_float
TOLERANCE = 1e-9


def require_positive_normal(v):
    if not math.isfinite(v) or v < sys.float_info.min:
        raise ValueError("positive normal required")
    return v


def effective_mass(tex, metres):
    a, b = sorted((tex, metres))
    return require_positive_normal(a * require_positive_normal(b / 1000.))


def forward(before, fraction):
    if fraction == 0.0:
        return before, 0.0
    if before is None or fraction is None:
        return None, None
    return require_positive_normal(before * (1 - fraction)), require_positive_normal(before * fraction)


def backward(after, fraction):
    if fraction == 0.0:
        return after, 0.0
    if after is None or fraction is None:
        return None, None
    before = require_positive_normal(after / (1 - fraction))
    return before, require_positive_normal(before * fraction)


def floating_ledger(tex, metres, p, q, retained):
    mass = effective_mass(tex, metres)
    if retained:
        net = mass
        intermediate, q_loss = backward(net, q)
        gross, p_loss = backward(intermediate, p)
    else:
        gross = mass
        intermediate, p_loss = forward(gross, p)
        net, q_loss = forward(intermediate, q)
    return gross, p_loss, intermediate, q_loss, net


def known_subtotal(values):
    # Independent high-precision lower-bound oracle. Missing observations
    # prevent a total, but neither mask overflow nor count as a known zero.
    with localcontext() as ctx:
        ctx.prec = 90
        known = sum((D(v) for v in values if v is not None), Decimal(0))
        if not math.isfinite(float(known)):
            raise ValueError("known subtotal overflow")
        return None if any(v is None for v in values) else float(known)


def subtotal_controls():
    cases = 0
    for unknown_at in range(3):
        for known in (1e308, 1e305):
            rows = [None if i == unknown_at else known for i in range(3)]
            try:
                assert known_subtotal(rows) is None
            except ValueError:
                assert known == 1e308
            else:
                assert known == 1e305
            cases += 1
    # A partial feed must not erase its known leaves in material validation.
    for known in (1e308, 1e305):
        feeds = [[known, None], [known]]
        assert known_subtotal(feeds[0]) is None
        assert known_subtotal([known_subtotal(f) for f in feeds]) is None
        try:
            assert known_subtotal([v for f in feeds for v in f]) is None
        except ValueError:
            assert known == 1e308
        else:
            assert known == 1e305
        cases += 1
    assert known_subtotal([2., 4., 0.]) == 6.
    return cases


def decimal_ledger(tex, metres, p, q, retained):
    with localcontext() as ctx:
        ctx.prec = 90
        mass = D(tex) * D(metres) / Decimal(1000)
        p, q = D(p), D(q)
        gross = mass / ((1 - p) * (1 - q)) if retained else mass
        intermediate = gross * (1 - p)
        net = mass if retained else intermediate * (1 - q)
        return tuple(float(x) for x in (gross, gross * p, intermediate, intermediate * q, net))


def close(a, b):
    if b == 0:
        assert a == 0
        return 0.
    error = abs(a / b - 1)
    assert math.isfinite(error) and error <= TOLERANCE, (a, b)
    return error


class Rng:
    def __init__(self, seed):
        self.seed = seed

    def unit(self):
        self.seed = (self.seed * 6364136223846793005 + 1442695040888963407) & ((1 << 64) - 1)
        return (self.seed >> 11) / (1 << 53)


def main():
    cotton = Decimal("453.59237") * 1000 / (840 * Decimal("0.9144"))
    ne30 = float(cotton / 30)
    close(ne30, 19.68470824827452)
    # Explicit sample area 100 cm². No visual-density cap.
    thick_g = effective_mass(40., 100.) + effective_mass(20., 80.)
    thick_gsm = thick_g / (100. / 10000.)
    close(thick_gsm, 560.)

    # SCY uses core source length = drafted allocation / draft, and cover
    # source feed separately. Plated elastane remains its own feed.
    core = floating_ledger(18. / 9., 300. / 3., 0., .1, False)
    cover = floating_ledger(15. / 9., 240., 0., .05, False)
    plating = floating_ledger(22. / 10., 100., 0., 0., False)
    covered_gross = math.fsum(row[0] for row in (core, cover, plating))
    covered_retained = math.fsum(row[-1] for row in (core, cover, plating))
    close(covered_gross, .82)
    close(covered_retained, .78)

    nominal_finished = 2 * ne30 / .95
    ply = floating_ledger(nominal_finished, 100., .1, .2, False)
    close(ply[-1], nominal_finished * .1 * .9 * .8)
    retained_ply = floating_ledger(40., 100., .1, .2, True)
    close(retained_ply[-1], 4.)
    close(retained_ply[0], 5. / .9)
    assert forward(None, 0.) == (None, 0.)
    assert forward(2., None) == (None, None)
    assert backward(4., None) == (None, None)
    assert backward(4., 0.) == (4., 0.)
    extrema = [effective_mass(sys.float_info.max, 1e-305),
               effective_mass(sys.float_info.min, 1e308)]
    with localcontext() as ctx:
        ctx.prec = 90
        close(extrema[0], float(D(sys.float_info.max) * D(1e-305) / 1000))
        close(extrema[1], float(D(sys.float_info.min) * D(1e308) / 1000))
    for tex, metres in ((sys.float_info.max, 1e308), (sys.float_info.min, 1.)):
        try:
            effective_mass(tex, metres)
        except ValueError:
            pass
        else:
            raise AssertionError("unrepresentable mass accepted")

    subtotal_case_count = subtotal_controls()
    rng = Rng(0x202_197_201)
    relative = closure = 0.
    for i in range(COUNT):
        tex = 1. + 200. * rng.unit()
        metres = .01 + 1000. * rng.unit()
        p, q = .4 * rng.unit(), .4 * rng.unit()
        area = .001 + 2. * rng.unit()
        retained = i % 2 == 1
        actual = floating_ledger(tex, metres, p, q, retained)
        expected = decimal_ledger(tex, metres, p, q, retained)
        relative = max(relative, *(close(a, b) for a, b in zip(actual, expected)))
        gross, p_loss, intermediate, q_loss, net = actual
        gsm = net / area
        with localcontext() as ctx:
            ctx.prec = 90
            expected_gsm = float(D(expected[-1]) / D(area))
        relative = max(relative, close(gsm, expected_gsm))
        closure = max(closure, close(intermediate + p_loss, gross),
                      close(net + q_loss, intermediate), close(net + p_loss + q_loss, gross),
                      close(gsm * area, net))
    print("MASS_LEDGER_202_ORACLE_PASS", json.dumps({
        "sample_count": COUNT, "mass_fields_and_gsm_max_relative_error": relative,
        "known_subtotal_order_and_hierarchy_controls": subtotal_case_count,
        "closure_max_relative_error": closure, "ne30_tex": ne30,
        "thick_retained_g": thick_g, "thick_gsm": thick_gsm,
        "scy_plating_gross_g": covered_gross, "scy_plating_retained_g": covered_retained,
        "ply_gross_g": ply[0], "ply_retained_g": ply[-1],
        "retained_boundary_gross_g": retained_ply[0], "finite_extreme_masses_g": extrema,
        "unrepresentable_mass_rejected": True, "explicit_zero_loss_distinct_from_unknown": True,
        "scope": "Python dimensional formula and Decimal oracle only; Rust integration must execute separately",
    }, sort_keys=True))


if __name__ == "__main__":
    main()
