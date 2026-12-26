#!/usr/bin/env python3
"""Read-only toe-gap observations (#118A), not a collision or fit proof."""

from __future__ import annotations

import argparse
from bisect import bisect_right
from collections import Counter
from dataclasses import dataclass
import hashlib
import json
import math
from pathlib import Path
import statistics

FILE_LIMIT = 32 << 20
TRIANGLE_LIMIT = 200_000
DOUBLE_AREA_EPSILON = 1e-15  # m²
ON_SURFACE = 1e-7  # m; numerical sign tolerance, not a fit target
RAYS = ((1., .413782, .273139), (-.231613, 1., .51729), (.317593, -.451583, 1.))


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def add(a, b):
    return tuple(x + y for x, y in zip(a, b))


def scale(x, s):
    return tuple(a * s for a in x)


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return (y * w - z * v, z * u - x * w, x * v - y * u)


def norm2(a):
    return dot(a, a)


def source(path, cap=FILE_LIMIT):
    if not path.is_file():
        raise ValueError(f"{path.name}: expected a regular file")
    with path.open("rb") as stream:
        data = stream.read(cap + 1)
    if len(data) > cap:
        raise ValueError(f"{path.name}: input exceeds byte limit")
    return data


def sha(data):
    return hashlib.sha256(data).hexdigest()


def position(values):
    if len(values) != 3 or not all(
        type(v) in (float, int) and math.isfinite(v) and abs(v) <= 3 for v in values
    ):
        raise ValueError("expected a finite three-component position in metre space within ±3 m")
    return tuple(values)


@dataclass(frozen=True)
class Mesh:
    vertices: tuple
    faces: tuple

    def triangle(self, face):
        return tuple(self.vertices[i] for i in face)


def obj(data):
    vertices, faces = [], []
    for line in data.decode("utf-8").splitlines():
        words = line.partition("#")[0].split()
        if not words or words[0] == "o":
            continue
        if words[0] == "v" and len(words) == 4:
            vertices.append(position([float(v) for v in words[1:]]))
        elif words[0] == "f" and len(words) == 4:
            faces.append(tuple(int(v) - 1 for v in words[1:]))
        else:
            raise ValueError("expected metre-space, position-only triangle OBJ")
        if len(vertices) > TRIANGLE_LIMIT or len(faces) > TRIANGLE_LIMIT:
            raise ValueError("diagnostic mesh count exceeds limit")
    if not vertices or not faces or any(
        len(set(t)) != 3 or min(t) < 0 or max(t) >= len(vertices) for t in faces
    ):
        raise ValueError("invalid triangle OBJ index or empty mesh")
    return Mesh(tuple(vertices), tuple(faces))


def triangle_area(tri):
    a, b, c = tri
    return math.sqrt(norm2(cross(sub(b, a), sub(c, a)))) * .5


def triangle_bounds(tri):
    return tuple(min(v) for v in zip(*tri)), tuple(max(v) for v in zip(*tri))


def box_distance2(p, bounds):
    return sum(max(0., lo - v, v - hi) ** 2 for v, lo, hi in zip(p, *bounds))


def point_segment2(p, a, b):
    delta = sub(b, a)
    t = max(0., min(1., dot(sub(p, a), delta) / norm2(delta)))
    return norm2(sub(p, add(a, scale(delta, t))))


def point_triangle2(p, tri):
    a, b, c = tri
    ab, ac = sub(b, a), sub(c, a)
    n, d = cross(ab, ac), sub(p, a)
    n2 = norm2(n)
    # Area coordinates of the perpendicular projection. If it is outside,
    # the closest point lies on one of the three segments.
    v, w = dot(cross(d, ac), n), dot(cross(ab, d), n)
    if v >= 0. and w >= 0. and v + w <= n2:
        return dot(d, n) ** 2 / n2
    return min(point_segment2(p, a, b), point_segment2(p, b, c), point_segment2(p, c, a))


def ray_box(origin, ray, bounds):
    # All the fixed parity rays are oblique.
    near, far = 0., math.inf
    for o, d, lo, hi in zip(origin, ray, *bounds):
        a, b = (lo - o) / d, (hi - o) / d
        near, far = max(near, min(a, b)), min(far, max(a, b))
        if far < near:
            return False
    return True


def ray_triangle(origin, ray, tri):
    a, b, c = tri
    ab, ac = sub(b, a), sub(c, a)
    q, s = cross(ray, ac), sub(origin, a)
    det = dot(ab, q)
    if abs(det) <= DOUBLE_AREA_EPSILON:
        return None
    r = cross(s, ab)
    u, v, t = dot(s, q) / det, dot(ray, r) / det, dot(ac, r) / det
    edge = min(u, v, 1. - u - v)
    if edge < -1e-9 or t <= ON_SURFACE:
        return None
    return t, edge <= 1e-9


@dataclass
class Node:
    bounds: tuple
    ids: tuple = ()
    children: tuple = ()


def topology(mesh, degenerate):
    # Join exact-position UV copies without tolerance-welding real gaps.
    ids = {}
    welded = tuple(ids.setdefault(v, len(ids)) for v in mesh.vertices)
    edges, orientation = Counter(), Counter()
    for tri in mesh.faces:
        a, b, c = (welded[i] for i in tri)
        for x, y in ((a, b), (b, c), (c, a)):
            key = (min(x, y), max(x, y))
            edges[key] += 1
            orientation[key] += 1 if x < y else -1
    boundary = sum(n == 1 for n in edges.values())
    non_manifold = sum(n > 2 for n in edges.values())
    wrong_winding = sum(n == 2 and orientation[e] != 0 for e, n in edges.items())
    return {
        "exact_position_seam_copies": len(welded) - len(ids),
        "boundary_edges": boundary,
        "non_manifold_edges": non_manifold,
        "inconsistently_directed_shared_edges": wrong_winding,
        "degenerate_triangles_skipped": degenerate,
        "parity_eligible_topology": not any((boundary, non_manifold, wrong_winding, degenerate)),
        "limitation": "edge audit and ray agreement; no self-intersection certificate",
    }


class Surface:
    def __init__(self, mesh):
        self.triangles = tuple(mesh.triangle(t) for t in mesh.faces)
        self.areas = tuple(triangle_area(t) for t in self.triangles)
        bounds = tuple(triangle_bounds(t) for t in self.triangles)
        valid = [i for i, a in enumerate(self.areas) if a * 2 > DOUBLE_AREA_EPSILON]
        if not valid:
            raise ValueError("no nondegenerate target triangles")

        def build(ids):
            lo = tuple(min(bounds[i][0][j] for i in ids) for j in range(3))
            hi = tuple(max(bounds[i][1][j] for i in ids) for j in range(3))
            if len(ids) <= 8:
                return Node((lo, hi), tuple(ids))
            axis = max(range(3), key=lambda j: hi[j] - lo[j])
            ids.sort(key=lambda i: bounds[i][0][axis] + bounds[i][1][axis])
            mid = len(ids) // 2
            return Node((lo, hi), children=(build(ids[:mid]), build(ids[mid:])))

        self.tree = build(valid)
        self.audit = topology(mesh, len(self.areas) - len(valid))

    def distance(self, p):
        best = math.inf
        stack = [self.tree]
        while stack:
            node = stack.pop()
            if box_distance2(p, node.bounds) > best:
                continue
            if node.ids:
                for i in node.ids:
                    best = min(best, point_triangle2(p, self.triangles[i]))
            else:
                a, b = node.children
                if box_distance2(p, a.bounds) > box_distance2(p, b.bounds):
                    a, b = b, a
                stack.extend((b, a))
        return math.sqrt(best)

    def inside(self, p):
        if not self.audit["parity_eligible_topology"]:
            return "unknown_topology"
        votes = []
        for ray in RAYS:
            stack, hits = [self.tree], []
            while stack:
                node = stack.pop()
                if not ray_box(p, ray, node.bounds):
                    continue
                for i in node.ids:
                    hit = ray_triangle(p, ray, self.triangles[i])
                    if hit is not None:
                        hits.append(hit)
                stack.extend(node.children)
            hits.sort()
            if any(edge for _, edge in hits) or any(
                b[0] - a[0] <= ON_SURFACE for a, b in zip(hits, hits[1:])
            ):
                return "unknown_ray_boundary"
            votes.append(len(hits) % 2)
        if len(set(votes)) != 1:
            return "unknown_ray_disagreement"
        return "inside" if votes[0] else "outside"


def halton(i, base):
    f, t = 1., 0.
    while i:
        i, r = divmod(i, base)
        f /= base
        t += f * r
    return t


def area_samples(surface, ids, count):
    # Equal-area strata select faces; independent low-discrepancy
    # barycentrics select interior points on those faces.
    prefix, total = [], 0.
    for i in ids:
        total += surface.areas[i]
        prefix.append(total)
    for i in range(count):
        a, b, c = surface.triangles[ids[bisect_right(prefix, total * ((i + .5) / count))]]
        u, v = math.sqrt(halton(i + 1, 2)), halton(i + 1, 3)
        yield add(add(scale(a, 1. - u), scale(b, u * (1. - v))), scale(c, u * v))


def stats_mm(values):
    if not values:
        return None
    values = sorted(values)

    def q(p):
        x = (len(values) - 1) * p
        a, b = math.floor(x), math.ceil(x)
        return 1000 * (values[a] + (x - a) * (values[b] - values[a]))

    return dict(min=q(0), p05=q(.05), p50=q(.5), p95=q(.95), max=q(1))


def selected(surface, lo, hi):
    # Historical region: all three vertices lie strictly inside the box.
    # Partial crossing faces are not clipped and are not sampled.
    return [i for i, tri in enumerate(surface.triangles)
            if surface.areas[i] * 2 > DOUBLE_AREA_EPSILON
            and all(all(l < v < h for v, l, h in zip(point, lo, hi)) for point in tri)]


def direction(src, ids, dst, count, near):
    tags, unsigned, signed = Counter(), [], []
    for p in area_samples(src, ids, count) if ids else ():
        distance = dst.distance(p)
        tag = "on_surface" if distance <= ON_SURFACE else dst.inside(p)
        tags[tag] += 1
        unsigned.append(distance)
        if tag in ("inside", "outside", "on_surface"):
            signed.append(-distance if tag == "inside" else distance if tag == "outside" else 0.)
    total = len(unsigned)
    return {
        "candidate_faces": len(ids),
        "area_m2": sum(src.areas[i] for i in ids),
        "sample_count": total,
        "unsigned_distance_mm": stats_mm(unsigned),
        "signed_known_distance_mm": stats_mm(signed),
        "sign_class_counts": dict(sorted(tags.items())),
        "classified_fraction": len(signed) / total if total else None,
        "sample_near_fraction_unsigned": sum(v <= near for v in unsigned) / total if total else None,
        "sample_inside_fraction_known_only": tags["inside"] / len(signed) if signed else None,
    }


def dorsal_height(surface, x, z):
    # Top envelope at a declared section location. Missing support is not zero.
    heights = []
    for a, b, c in surface.triangles:
        ab, ac, d = sub(b, a), sub(c, a), (x - a[0], 0., z - a[2])
        det = ab[0] * ac[2] - ab[2] * ac[0]
        if abs(det) <= DOUBLE_AREA_EPSILON:
            continue
        u = (d[0] * ac[2] - d[2] * ac[0]) / det
        v = (ab[0] * d[2] - ab[2] * d[0]) / det
        if min(u, v, 1. - u - v) >= -1e-10:
            heights.append(a[1] + u * ab[1] + v * ac[1])
    return max(heights, default=None)


def analyze(body, sock, config, samples, near_mm):
    if type(samples) is not int or not 32 <= samples <= 8192 or not .01 <= near_mm <= 30:
        raise ValueError("samples must be 32..8192 and near threshold .01..30 mm")
    if not isinstance(config, dict) or type(config.get("schema")) is not int or (
        config["schema"] != 1 or config.get("units") != "m"
    ):
        raise ValueError("expected diagnostic region schema 1, m")
    regions = config["regions"]
    probes = config.get("dorsal_probes", [])
    if not isinstance(regions, list) or not 1 <= len(regions) <= 24:
        raise ValueError("declare 1..24 measurement regions")
    if samples * len(regions) > 32768:
        raise ValueError("combined diagnostic sample budget exceeds limit")
    if not isinstance(probes, list) or len(probes) > 64:
        raise ValueError("declare at most 64 dorsal section probes")

    def forward(surface, ids):
        return max((p[2] for i in ids for p in surface.triangles[i]), default=None)

    body, sock = Surface(body), Surface(sock)
    result = {
        "schema": 1,
        "distance_units": "mm",
        "sample_near_threshold_mm": near_mm,
        "sample_near_semantics": "unsigned geometric proximity, not physical contact",
        "sign_semantics": "inside/outside target; reverse inside is not penetration",
        "topology": {"body": body.audit, "stocking": sock.audit},
        "regions": {},
        "dorsal_probes": {},
    }
    for region in regions:
        label = region["name"]
        lo, hi = position(region["min"]), position(region["max"])
        if not isinstance(label, str) or not label or label in result["regions"] or any(
            a >= b for a, b in zip(lo, hi)
        ):
            raise ValueError("invalid or duplicated diagnostic region")
        sb, bb = selected(sock, lo, hi), selected(body, lo, hi)
        legacy = [body.distance(tuple(statistics.mean(c) for c in zip(*sock.triangles[i])))
                  for i in sb]
        sock_z, body_z = forward(sock, sb), forward(body, bb)
        result["regions"][label] = {
            "region_bounds_m": [lo, hi],
            "legacy_unweighted_stocking_face_centroids_mm": stats_mm(legacy),
            "stocking_forward_tip_delta_mm": (
                (sock_z - body_z) * 1000 if sock_z is not None and body_z is not None else None
            ),
            "stocking_to_body": direction(sock, sb, body, samples, near_mm / 1000),
            "body_to_stocking": direction(body, bb, sock, samples, near_mm / 1000),
        }
    for probe in probes:
        label = probe["name"]
        x, _, z = position((probe["x_m"], 0., probe["z_m"]))
        if not isinstance(label, str) or not label or label in result["dorsal_probes"]:
            raise ValueError("invalid or duplicated section probe")
        b, s = dorsal_height(body, x, z), dorsal_height(sock, x, z)
        result["dorsal_probes"][label] = {
            "body_y_mm": None if b is None else 1000 * b,
            "stocking_y_mm": None if s is None else 1000 * s,
        }
    return result


def bind_digest(data, expected):
    digest = sha(data)
    if expected is not None and digest != expected:
        raise ValueError("input SHA-256 disagrees with expected snapshot")
    return digest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("body", "stocking", "regions", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    for name in ("body", "stocking", "regions"):
        parser.add_argument(f"--{name}-sha256")
    parser.add_argument("--samples", type=int, default=512)
    parser.add_argument("--near-mm", type=float, default=2.)
    args = parser.parse_args()
    try:
        body, sock, regions = source(args.body), source(args.stocking), source(args.regions, 64 << 10)
        lineage = {
            "body_obj_sha256": bind_digest(body, args.body_sha256),
            "stocking_obj_sha256": bind_digest(sock, args.stocking_sha256),
            "region_manifest_sha256": bind_digest(regions, args.regions_sha256),
        }
        report = analyze(obj(body), obj(sock), json.loads(regions), args.samples, args.near_mm)
        report["input_lineage"] = lineage
        with args.output.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True, allow_nan=False)
            stream.write("\n")
    except (KeyError, TypeError, ValueError, OSError, OverflowError) as error:
        parser.exit(2, f"toe gap diagnostic: {error}\n")


if __name__ == "__main__":
    main()
