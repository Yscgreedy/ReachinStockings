"""Controlled extension to #100A. The original v1 hashes stay fixed."""

import hashlib
import json
import math

from measure_optical_coupon import load_fixture

ANGLES = (0, 45, 60, 75, 85)
SAMPLES = {
    "coupon": [121, 66, 0],
    "20d": [159, 60, 0],
    "20d-stretched": [116, 66, 0],
    "100d": [0, 0, 252],
    "100d-stretched": [0, 0, 216],
    "hole": [0, 0, 0],
    "opaque": [255, 0, 0],
    "full": [255, 128, 0],
    "invalid": [32, 64, 0],
}


def cases():
    for axis in ("u", "v"):
        for name in SAMPLES:
            for angle in ANGLES:
                yield name, axis, angle, 30, 1
        for angle in ANGLES:
            yield "coupon", axis, angle, 30, 2
        for angle in (-65, -50, -40, -35, -30, -25, -20, -10):
            yield "coupon", axis, angle, 30, 1
        for angle in (-20, 0, 10, 20, 25, 35, 40, 50, 65, 75, 85):
            yield "coupon", axis, -30, angle, 1


def key(case):
    return "{}-{}-v{}-l{}-x{}".format(*case)


def fixture():
    scene, _, digest = load_fixture()
    mat = scene["synthetic_material"]
    if mat["optics_rgb8"] != SAMPLES["coupon"]:
        raise ValueError("unexpected v1 material")
    return scene, hashlib.sha256(json.dumps([digest, SAMPLES, list(cases())]).encode()).hexdigest()


def reference(name, angle, layers=1):
    c, g, b = (v / 255 for v in SAMPLES[name])
    mu = abs(math.cos(math.radians(angle)))
    if g > c:
        return {"gain": (1 - 55 / 255) ** layers, "hole": None, "fiber": None, "mode": "fallback"}
    hole = 1 - c - b
    fiber = c * (g / c) ** (max(0.09, mu) ** -1.05) if c else 0
    return {
        "gain": (hole + fiber) ** layers,
        "hole": hole,
        "fiber": fiber,
        "mode": "static" if b else "dynamic",
    }


if __name__ == "__main__":
    _, fingerprint = fixture()
    print(
        json.dumps(
            {
                "fixture": fingerprint,
                "rows": [
                    {
                        "id": key(c),
                        "rgb": SAMPLES[c[0]],
                        "v_axis": c[1] == "v",
                        "view": c[2],
                        "light": c[3],
                        "layers": c[4],
                    }
                    for c in cases()
                ],
            }
        )
    )
