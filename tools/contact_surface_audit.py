"""Independent #110 contact audit. Put the #139 diagnostic on PYTHONPATH.

Consumes freshly generated #119B snapshots, never substitutes their provenance
for #139's historical pinned manifests. See docs/CONTACT_SURFACE.md.
"""
import argparse
from collections import Counter, defaultdict
import json
import math
from pathlib import Path
import subprocess
import struct

import local_curvature_feasibility as qa

# This independent audit checks the production #140 cap, not the looser
# historic #139 quadratic-trial search bound (qa.MAX_MOVE).
CONTACT_TRUST_M = 0.00049


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def position_from_example(tokens):
    # The Rust example writes shortest round-trip f32 decimal strings.
    # Restore the actual f32 positions before testing the strict metre cap.
    check(len(tokens) == 3, "invalid example position")
    point = tuple(struct.unpack("<f", struct.pack("<f", float(value)))[0] for value in tokens)
    check(all(math.isfinite(value) for value in point), "nonfinite example position")
    return point


def checked_motion(row):
    moves = [qa.norm(qa.sub(a, b)) for _, a, b in row]
    check(moves and all(math.isfinite(move) for move in moves), "invalid patch motion")
    move = max(moves)
    check(0 < move <= CONTACT_TRUST_M, "unchanged or excessive motion")
    return move


def chart_for(frame, body):
    radius = frame.radius + qa.CHART_Z_LIMIT
    bounds = tuple(tuple(x + d for x in frame.center) for d in (-radius, radius))
    chart = []
    for i in qa.aabb_ids(body, bounds):
        a, b, c = body.triangles[i]
        n = qa.unit(qa.cross(qa.sub(b, a), qa.sub(c, a)))
        chart.append((tuple(map(frame.local, (a, b, c))), qa.dot(n, frame.normal) > .65))
    return chart


def measure(row, k, frame, chart, gaps, body, shell, incident):
    points = {r[0]: r[k] for r in row}
    groups = [row[i:i+3] for i in range(0, len(row), 3)]
    triangles = [tuple(r[k] for r in group) for group in groups]
    check(len(points) == 15 and len(triangles) == 16, "incomplete patch")
    check(not qa.collisions(triangles, body)["possible_or_uncertain_pairs"], "body hit")
    check(not qa.collisions(triangles, shell, incident)["possible_or_uncertain_pairs"], "shell hit")
    samples = list(points.items())
    for group, (a, b, c) in zip(groups, triangles):
        check(qa.dot(qa.cross(qa.sub(b, a), qa.sub(c, a)), frame.normal) > 0, "flip")
        samples.append(tuple(qa.blend([r[j] for r in group], (1/3,)*3) for j in (0, k)))
    errors, distances, reverse = [], [], []
    for w, p in samples:
        x, y, z = frame.local(p)
        h = qa.chart_height((x, y), chart)
        errors.append(z - h - qa.dot(w, gaps))
        distances.append(body.distance(p))
        check(body.inside(p) == "outside", "ambiguous or inside")
        q = frame.world((x, y, h))
        reverse.append(min(qa.point_triangle2(q, t) for t in triangles) ** .5)
    check(min(distances) >= qa.MIN_GAP, "gap floor")
    return dict(registered_rms_mm=1000*qa.rms(errors), max_m=max(distances),
                forward_mm=qa.stats_mm(distances), reverse_mm=qa.stats_mm(reverse))


def audit(directory, rows):
    snap = json.loads((directory / "snapshot.json").read_bytes())
    check(snap["fixture"] == directory.name and snap["topology_matches"], "wrong fixture")
    for file in ("body.obj", "stocking-lod0.obj", "frames.json", "recipe.rsk.json"):
        check(qa.sha(qa.source(directory / file)) == snap["hashes"][file], "snapshot changed")
    body = qa.Surface(qa.obj(qa.source(directory / "body.obj")))
    stock = qa.obj(qa.source(directory / "stocking-lod0.obj"))
    shell = qa.Surface(stock)
    results = {}
    for side in (-1, 1):
        eligible = qa.eligible_faces(stock, side)
        for anchor in qa.ANCHOR_Y:
            i, _ = min((p for p in eligible if p[0] not in results),
                       key=lambda p: (abs(p[1]-anchor), p[0]))
            tri = stock.triangle(stock.faces[i])
            frame = qa.Frame.from_triangle(tri)
            chart = chart_for(frame, body)
            gaps = [-qa.chart_height(frame.local(p), chart) for p in tri]
            incident = {j for j, f in enumerate(stock.faces) if set(f) & set(stock.faces[i])}
            row = rows[directory.name, i]
            for w, a, b in row:
                check(qa.norm(qa.sub(a, qa.blend(tri, w))) < 2e-7, "linear mismatch")
                check(min(w) > 0 or a == b, "changed perimeter")
            move = checked_motion(row)
            old = qa.trial(stock, body, i, shell)
            lin, solved = (measure(row, k, frame, chart, gaps, body, shell, incident) for k in (1, 2))
            check(solved["max_m"] <= lin["max_m"] + qa.MAX_GAP_INCREASE, "gap increase")
            check(solved["registered_rms_mm"] < lin["registered_rms_mm"], "no improvement")
            results[i] = dict(quadratic=old.get("reason", old["status"]), linear=lin,
                              contact=solved, max_move_mm=1000*move)
    return dict(snapshot=snap, trials=results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("example", type=Path)
    args = parser.parse_args()
    output = subprocess.check_output([args.example.resolve(), args.fixtures], text=True)
    rows = defaultdict(list)
    for line in output.splitlines():
        name, i, a, b, c, *p = line.split()
        rows[name, int(i)].append((tuple(int(x)/4 for x in (a, b, c)),
                                   position_from_example(p[:3]), position_from_example(p[3:])))
    result = {n: audit(args.fixtures / n, rows) for n in ("standard", "generic", "athletic")}
    trials = [t for data in result.values() for t in data["trials"].values()]
    summary = {k: qa.rms([t[k]["registered_rms_mm"] for t in trials])
               for k in ("linear", "contact")}
    print(json.dumps(dict(registered_rms_mm=summary,
                          quadratic=Counter(t["quadratic"] for t in trials),
                          fixtures=result), indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
