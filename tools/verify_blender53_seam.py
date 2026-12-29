"""Validate the current Blender seam run without importing bpy or golden float strings."""
import hashlib
import json
import math
from pathlib import Path
import re
import sys

XS = range(6, 51, 2)
SOURCE = [341, [244, 258, 271]]


def require(condition, what):
    if not condition:
        raise ValueError(what)


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "duplicate JSON key")
    return obj


def parse(raw):
    return json.loads(raw, object_pairs_hook=unique)


def number(x):
    require(type(x) in (int, float) and math.isfinite(x), "invalid number")
    return x


def vec(values, n):
    require(type(values) is list and len(values) == n, "invalid vector")
    return list(map(number, values))


def alpha(raw, uv):
    x, y = uv[0] * 256 - .5, (1 - uv[1]) * 256 - .5
    i, j = math.floor(x), math.floor(y)
    require(0 <= i < 255 and 0 <= j < 255, "outside calf texture")

    def row(k):
        a = 4 * (k * 256 + i) + 3
        return raw[a] + (raw[a+4] - raw[a]) * (x-i)

    return row(j) + (row(j+1) - row(j)) * (y-j)


def anchors(data, athletic, identity):
    require(len(data["lods"]) == 3 and data["source"] == identity, "source identity")
    baseline = {}
    for level, lod in enumerate(data["lods"]):
        require(lod["level"] == f"Lod{level}" and len(lod["endpoints"]) == 2, "LOD roles")
        face, ids = lod["endpoints"][0]["output"]
        require(type(face) is int and face >= 0 and len(ids) == len(set(ids)) == 3 and
                all(type(i) is int and 0 <= i < len(lod["uvs"]) for i in ids) and
                lod["indices"][3*face:3*face+3] == ids and (level or [face, ids] == identity),
                "ordered face")
        corners = [vec(lod["uvs"][i], 2) for i in ids]
        if level == 0:
            original = corners
        require(corners == original, "retained corner drift")
        for pose, endpoint in enumerate(lod["endpoints"]):
            require(endpoint["output"] == [face, ids], "pose topology")
            for x, sample in zip(XS, endpoint["samples"], strict=True):
                uv = vec(sample["uv"], 2)
                address = sample["address"]
                require(sample["x"] == x and address["address"]["chart"]["side"] == ("left" if athletic else "right")
                        and address["u_winding"] == 0, "anchor role")
                a = address["address"]
                require(a["schema_version"] == 1 and a["chart"] == dict(piece_id="stocking", chart_id="raw-uv", region="calf",
                                           mapping_version=1, side="left" if athletic else "right")
                        and a["rest_pattern"] == {"id": "phase-only", "revision": 1}
                        and a["needle_count"] == a["course_count"] == 128, "chart identity")
                require(baseline.setdefault(x, (uv, address)) == (uv, address), "source drift")
                weights = (8/64, x/64, (56-x)/64)
                for field, values in ((lod["uvs"], uv), (endpoint["positions"], vec(sample["xyz"], 3))):
                    for axis, value in enumerate(values):
                        actual = sum(w * number(field[i][axis]) for w, i in zip(weights, ids))
                        require(actual == value, "anchor detached from ordered corners")
                for name, value in zip(("needle", "course"), uv):
                    part = address["address"][name]
                    require(type(part["index"]) is int and 0 <= number(part["fraction"]) < 1 and
                            part["index"] + part["fraction"] == 128 * value, "chart coordinate")
                yield level, pose, x, face, ids, uv, sample


def require_static_alpha(recipe):
    # ExportProfile.optics_v1 defaults to false and omits false on serialization.
    export = recipe["export"]
    require(type(export) is dict and export.get("optics_v1", False) is False,
            "static alpha required")


def verify(fixture, root, *extra):
    require(len(extra) in (0, 2), "expected archive and library")
    athletic = bool(extra)
    identity = [1343, [740, 782, 784]] if athletic else SOURCE
    run = root / "run"
    source = run / "input/source.json"
    textures = [run / f"input/seam-{state}.rgba" for state in ("false", "true")]
    readback = run / "readback.json"
    report = parse((run / "report.json").read_bytes())
    paths = [fixture, source, *textures, readback, *extra]
    hashes = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
    require(report["sha256"] == hashes, "current run SHA mismatch")
    require(report["blender"] == "5.3.0" and re.fullmatch("[a-f0-9]{12}", report["build"]),
            "unexpected Blender build")
    lines = (root / "host.log").read_text().splitlines()
    records = [s for s in lines if s.startswith(("PASS", "Rejected"))]
    require(len(records) == 6 and records[3:5] == [
        "Rejected static or incorrect pose", "Rejected missing seam"
    ] and records[-1].startswith("PASS ") and parse(records[-1][5:]) == report,
            "missing, duplicate or inconsistent host result")
    shifts = []
    for s in records[:3]:
        prefix, lo, hi = s.rsplit(" ", 2)
        require(prefix == "Rejected shifted UV 23" and .99 < float(lo) <= float(hi) < 1.01,
                "one-needle control")
        shifts.extend((float(lo), float(hi)))
    require(vec(report["shifted_needle_range"], 2) == [min(shifts), max(shifts)], "shift range")
    for name, count in (("samples", 276), ("certified", 138), ("shifted_controls", 69)):
        require(type(report[name]) is int and report[name] == count, name)

    data = parse(source.read_bytes())
    raw = [p.read_bytes() for p in textures]
    require(all(len(t) == 256*256*4 for t in raw) and raw[0] != raw[1], "seam texture roles")
    require(data["source"] == identity and len(data["lods"]) == 3 and
            data["recipe"]["pose"]["mannequin"] == ("cc0_female_athletic" if athletic else "cc0_female_standard") and
            data["recipe"]["silhouette"]["back_seam"] is True, "wrong fixture")
    if athletic:
        require_static_alpha(data["recipe"])
        for name, enabled in (("false", False), ("true", True)):
            recipe = parse((run / f"input/{name}.rsk.json").read_bytes())
            require(recipe["silhouette"]["back_seam"] is enabled, "seam recipe role")
            recipe["silhouette"]["back_seam"] = True
            require(recipe == data["recipe"], "operator recipe mismatch")
        installed = [s for s in lines if s.startswith("Installed ordered corners ")]
        require(len(installed) == 2, "installed corner count")
        for name, record in zip(("false", "true"), installed):
            prefix = f"Installed ordered corners {name} 1343 "
            require(record.startswith(prefix), "installed corner role")
            corners = parse(record[len(prefix):])
            require(len(corners) == len(set(corners)) == 3 and
                    all(type(i) is int and i >= 0 for i in corners), "installed corner identity")
    rows = parse(readback.read_bytes())
    require(len(rows) == 276, "readback count")
    indexed = {}
    for r in rows:
        key = tuple(r[k] for k in ("lod", "pose", "seam", "x"))
        require(all(type(i) is int for i in key) and key not in indexed, "duplicate or invalid role")
        indexed[key] = r

    uv_error, drift = [[], []], [[], []]
    residual, phase, position, motion, contrast = [], [], [], [], []
    for level, pose, x, face, ids, uv, sample in anchors(data, athletic, identity):
        px, py, pz = sample["xyz"]
        for seam in (0, 1):
            row = indexed[level, pose, seam, x]
            require([row["face"], row["ids"]] == [face, ids] and row["expected_uv"] == uv,
                    "readback source")
            point = vec(row["position"], 3)
            shaded = vec(row["shading_xyz"], 3)
            require(math.dist(point, [px, -pz, py]) < 1e-6, "pose mismatch")
            position.append(math.dist(shaded, point))
            first = indexed[0, 0, seam, x]
            for i, value in enumerate(vec(row["uv"], 2)):
                uv_error[i].append(128 * abs(value - uv[i]))
                drift[i].append(128 * abs(value - first["uv"][i]))
            expected = number(row["expected_alpha"])
            require(abs(expected - alpha(raw[seam], uv)) < 1e-9, "wrong alpha source")
            residual.append(abs(number(row["alpha"]) - expected))
            phase.append(abs(row["alpha"] - first["alpha"]))
        on = indexed[level, pose, 1, x]
        increase = on["alpha"] - indexed[level, pose, 0, x]["alpha"]
        if x == (32 if athletic else 36):
            contrast.append(increase)
        if x in (6, 50):
            require(abs(increase) <= 1, "unexpected seam at exterior")
        if pose:
            motion.append(math.dist(on["shading_xyz"], indexed[level, 0, 1, x]["shading_xyz"]))

    for key, values in (("max_cpu_uv_units", uv_error), ("max_phase_units", drift)):
        require(vec(report[key], 2) == list(map(max, values)) and max(report[key]) <= .1, key)
    for key, measured, passed in (
        ("max_cpu_alpha_lsb", max(residual), max(residual) <= 1),
        ("max_phase_alpha_lsb", max(phase), max(phase) <= 1),
        ("min_centre_contrast_lsb", min(contrast), min(contrast) > 100),
        ("min_pose_motion_m", min(motion), min(motion) > .05),
        ("max_position_error_m", max(position), max(position) < 2e-5),
    ):
        require(passed and math.isclose(number(report[key]), measured, rel_tol=1e-12, abs_tol=1e-15), key)
    print("BLENDER53_SEAM_PASS", hashes["source.json"], "138 certified, 276 samples, 69 shifted")


if __name__ == "__main__":
    verify(*map(Path, sys.argv[1:]))
