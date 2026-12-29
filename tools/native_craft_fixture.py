"""Load only the pinned, finite #195 local-stitch optical coupon contract.

No code or paths from the hand-off are executed. This is not a product recipe
or a general garment importer.
"""
import hashlib
import math
from pathlib import Path

import numpy as np

SIDE = 128
PIXELS = SIDE * SIDE
CASES = (
    "plain", "print", "same-color-jacquard", "contrast-plating", "equivalent-eyelet",
    "half-aperture", "full-aperture", "disabled", "declared-fixed",
)
ANGLES = (0, 45, 75)
# Geometric support, dynamic support, fixed support, open, packed RGB/A,
# geometric frontmost yarn role, tint, axis, conditional T0, roughness,
# expected packed-model alpha at 0/45/75 degrees.
G, C, F, H, R, T, B, A, ROLE, RED, GREEN, BLUE, AXIS, T0, ROUGH, A0, A45, A75 = range(18)
INTEGER_COLUMNS = (R, T, B, A, ROLE)


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def byte(v):
    return np.floor(255. * v + .5).astype(np.int64)


def opacity(c, t, f, angle):
    cos = max(.09, math.cos(math.radians(angle)))
    return f + c * (1. - np.power(t, 1. / cos))


def load(path, expected_sha):
    path = Path(path)
    require(path.is_file() and not path.is_symlink() and 0 < path.stat().st_size <= 32 * 1024**2,
            "fixture must be a bounded regular file")
    data = path.read_bytes()
    require(0 < len(data) <= 32 * 1024**2 and hashlib.sha256(data).hexdigest() == expected_sha,
            "fixture digest differs")
    lines = iter(data.decode("ascii").splitlines())
    require(next(lines, "") == "reachin-native-craft-fixture-v1\t128", "wrong fixture schema")
    result = {}
    for case in CASES:
        meta = next(lines, "").split("\t")
        require(len(meta) == 12 and meta[:2] == ["case", case], "wrong fixture case inventory")
        summary = np.array([float(x) for x in meta[2:]], dtype=np.float64)
        # Width, height, thickness, retained GSM, G/C/F/H, two role shares.
        require(len(summary) == 10 and np.isfinite(summary).all(), "invalid summary")
        # The contract has four lengths/measurements and six support means.
        require((summary[:4] > 0).all(), "invalid nominal measurement")
        values = np.empty((PIXELS, 18), dtype=np.float64)
        for i in range(PIXELS):
            fields = next(lines, "").split("\t")
            require(len(fields) == 20 and fields[:2] == ["texel", str(i)], "wrong texel inventory")
            fields = fields[2:]
            for col in INTEGER_COLUMNS:
                require(fields[col].isdigit() and fields[col] == str(int(fields[col])),
                        "packed channel or role is not a canonical unsigned integer")
            values[i] = [float(x) for x in fields]
        validate(case, summary, values)
        result[case] = (summary, values)
    require(next(lines, None) is None, "extra fixture rows")
    cross_validate(result)
    return result


def validate(case, summary, p):
    require(np.isfinite(p).all(), "nonfinite texel")
    g, c, f, h = p[:, :4].T
    role = p[:, ROLE]
    require(np.all((g == 0.) | (g == 1.)) and np.all(np.isin(role, (0, 1, 2)))
            and np.array_equal(g == 1., role != 0), "invalid geometry/role")
    require(np.all(c >= 0.) and np.all(c <= g) and np.all(f >= 0.) and np.all(f <= 1. - c)
            and np.all(h == 1. - c - f), "inconsistent source coverage")
    require(np.all((p[:, RED:BLUE+1] >= 0.) & (p[:, RED:BLUE+1] <= 1.))
            and np.all((p[:, ROUGH] >= 0.) & (p[:, ROUGH] <= 1.)), "invalid linear tint or roughness")
    expected_t0 = np.where(role == 1, float(np.float32(.4)), np.where(role == 2, .75, 1.))
    require(np.array_equal(expected_t0, p[:, T0]), "unexpected named feed optical parameter")
    expected_rough = np.where(role == 1, float(np.float32(.35)), np.where(role == 2, float(np.float32(.55)), .5))
    require(np.array_equal(expected_rough, p[:, ROUGH]), "unexpected named feed roughness")
    require(np.all(p[role == 0, RED:AXIS+1] == 0.), "geometry-free texel contains yarn")
    # Joint RGB8 packing: occupied, alpha and fixed round once together.
    occupied = byte(c+f)
    fixed = byte(f)
    alpha = byte(f+c*(1.-p[:,T0]))
    require(np.array_equal(p[:, R:A+1], np.column_stack((occupied-fixed, occupied-alpha, fixed, alpha))),
            "packed transmission does not conserve support")
    packed_cov = p[:,R]/255.
    packed_t = np.divide(p[:,T], p[:,R], out=np.zeros_like(c), where=p[:,R]>0.)
    packed_fixed = p[:,B]/255.
    for column, angle in zip((A0,A45,A75), ANGLES):
        expected = opacity(packed_cov, packed_t, packed_fixed, angle)
        require(np.max(np.abs(expected-p[:,column])) < 2e-6, "inconsistent packed alpha witness")
        require(np.max(np.abs(opacity(c,p[:,T0],f,angle)-expected)) <= 1./255.+2e-6,
                "angular quantization loss")
    averages = np.array([g.mean(), c.mean(), f.mean(), h.mean(), c[role==1].sum()/PIXELS, c[role==2].sum()/PIXELS])
    require(np.max(np.abs(summary[4:]-averages)) < 1e-12, "source summary does not match texels")
    if case in ("same-color-jacquard", "contrast-plating"):
        require(np.any((role==2)&(c>0.)), "decorative yarn missing")
    else:
        require(not np.any(role==2), "unexpected decorative yarn")


def cross_validate(cases):
    base_meta, base = cases["plain"]
    no_tint = [i for i in range(18) if i not in (RED,GREEN,BLUE)]
    require(np.array_equal(cases["disabled"][1], base), "disabled does not restore baseline")
    dye = cases["print"][1]
    require(np.array_equal(cases["print"][0],base_meta),"print summary must preserve ledger/coverage")
    require(np.array_equal(dye[:,no_tint],base[:,no_tint]) and np.any(dye[:,RED:BLUE+1]!=base[:,RED:BLUE+1]),
            "print must change tint only")
    for name in ("plain","equivalent-eyelet","half-aperture","full-aperture","disabled","declared-fixed"):
        m, p = cases[name]
        require(np.array_equal(m[:4],base_meta[:4]) and np.array_equal(p[:,G],base[:,G])
                and np.array_equal(p[:,ROLE:ROUGH+1],base[:,ROLE:ROUGH+1]), name+": equivalent geometry/material changed")
    for name, amount in (("half-aperture",.5),("full-aperture",0.),("declared-fixed",.5)):
        p=cases[name][1]
        require(np.array_equal(p[:,C],base[:,C]*amount), "aperture not applied once")
        if name=="declared-fixed":
            require(np.array_equal(p[:,F],1.-p[:,C]), "declared fixed partition differs")
        else:
            require(np.all(p[:,F]==0.), "unexpected fixed support")
    equivalent=cases["equivalent-eyelet"][1]
    require(np.any((equivalent[:,G]==1.)&(equivalent[:,C]==0.))
            and np.any(equivalent[:,C]>0.), "missing regional aperture on/off")
    jac=cases["same-color-jacquard"][1]
    require(np.all(jac[jac[:,ROLE]>0, RED:BLUE+1]==.04) and not np.array_equal(jac[:,G],base[:,G]),
            "same-color jacquard fixture does not exercise structure")
    plate=cases["contrast-plating"][1]
    require(np.all(plate[plate[:,ROLE]==2, RED:BLUE+1]==[.8,.1,.08]),"plated color missing")
    require(all(np.all(cases[k][1][:,F]==0.) for k in CASES if k!="declared-fixed"),
            "undeclared fixed support")


def observation_indices(cases):
    p=cases["plain"][1]
    q=cases["print"][1]
    j=cases["same-color-jacquard"][1]
    a=cases["contrast-plating"][1]
    e=cases["equivalent-eyelet"][1]
    changed=np.any(p[:,RED:BLUE+1]!=q[:,RED:BLUE+1],axis=1)
    masks=[
        p[:,C]==0., p[:,C]>0., changed, (p[:,C]>0.)&~changed,
        j[:,ROLE]==1, j[:,ROLE]==2, (j[:,G]>0.)&(p[:,G]==0.),
        a[:,ROLE]==1, a[:,ROLE]==2, (e[:,G]>0.)&(e[:,C]==0.),
        e[:,C]>0.,
    ]
    require(all(np.any(mask) for mask in masks), "fixture lacks observation cohort")
    # First distinct witnesses in source order; union gives actual matched texels.
    return list(dict.fromkeys(int(np.flatnonzero(mask)[0]) for mask in masks))
