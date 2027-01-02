#!/usr/bin/env python3
"""Read-only toe-gap observations (#118A/#118B), not a collision or fit proof."""

from __future__ import annotations

import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
from dataclasses import dataclass
import hashlib
import json
import math
import re
from pathlib import Path
import statistics
from xml.sax.saxutils import escape as xml_escape

FILE_LIMIT = 32 << 20
TRIANGLE_LIMIT = 200_000
DOUBLE_AREA_EPSILON = 1e-15  # m²
ON_SURFACE = 1e-7  # m; numerical sign tolerance, not a fit target
RAYS = ((1., .413782, .273139), (-.231613, 1., .51729), (.317593, -.451583, 1.))
VALID_SUBREGION_ROLES = frozenset({
    "contact_expected",
    "span_suspension_allowed",
    "cut_ring",
    "legacy_band",
})
VALID_SELECTION_RULES = frozenset({"all_vertices", "centroid"})
FRAME_ORTHO_TOL = 1e-4


# These helpers are also used by the curvature controls with six-component
# feature vectors. Keep their dimension-generic contract.
def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def add(a, b):
    return tuple(x + y for x, y in zip(a, b))


def scale(x, s):
    return tuple(a * s for a in x)


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def norm2(a):
    return dot(a, a)


# The diagnostic hot paths have known 3D operands.
def _sub3(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def _add3(a, b):
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def _scale3(x, s):
    return (x[0] * s, x[1] * s, x[2] * s)


def _dot3(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return (y * w - z * v, z * u - x * w, x * v - y * u)


def _norm2_3(a):
    return _dot3(a, a)


def normalize(a):
    n = math.sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])
    if not math.isfinite(n) or n <= 1e-12:
        raise ValueError("expected non-zero finite 3-vector")
    inv = 1.0 / n
    return (a[0] * inv, a[1] * inv, a[2] * inv)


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
    if not isinstance(values, (list, tuple)) or len(values) != 3 or not all(
        type(v) in (float, int) and math.isfinite(v) and abs(v) <= 3 for v in values
    ):
        raise ValueError("expected a finite three-component position in metre space within ±3 m")
    return (float(values[0]), float(values[1]), float(values[2]))


def unit_vector(values):
    vec = position(values)
    length = math.sqrt(vec[0] * vec[0] + vec[1] * vec[1] + vec[2] * vec[2])
    if abs(length - 1.0) > FRAME_ORTHO_TOL:
        raise ValueError("expected unit-length 3-vector")
    inv = 1.0 / length
    return (vec[0] * inv, vec[1] * inv, vec[2] * inv)


@dataclass(frozen=True)
class Mesh:
    vertices: tuple
    faces: tuple

    def triangle(self, face):
        return (self.vertices[face[0]], self.vertices[face[1]], self.vertices[face[2]])


@dataclass(frozen=True)
class Frame:
    name: str
    side: str | None
    origin: tuple | None
    lateral: tuple | None
    up: tuple | None
    forward: tuple | None
    unsupported_fallback: str | None = None
    confidence: float | None = None
    heel_s_m: float | None = None
    toe_s_m: float | None = None
    cut_s_m: float | None = None
    distal_peaks_local_m: tuple = ()
    foot_local_bounds_m: tuple | None = None

    @property
    def has_axes(self):
        return (
            self.origin is not None
            and self.lateral is not None
            and self.up is not None
            and self.forward is not None
        )

    def to_local(self, p):
        ox, oy, oz = self.origin
        dx, dy, dz = p[0] - ox, p[1] - oy, p[2] - oz
        lx, ly, lz = self.lateral
        ux, uy, uz = self.up
        fx, fy, fz = self.forward
        return (dx * lx + dy * ly + dz * lz, dx * ux + dy * uy + dz * uz, dx * fx + dy * fy + dz * fz)

    def vec_to_local(self, v):
        vx, vy, vz = v
        lx, ly, lz = self.lateral
        ux, uy, uz = self.up
        fx, fy, fz = self.forward
        return (vx * lx + vy * ly + vz * lz, vx * ux + vy * uy + vz * uz, vx * fx + vy * fy + vz * fz)


def parse_frame(name, raw):
    if not isinstance(raw, dict):
        raise ValueError(f"frame '{name}': expected object")
    side = raw.get("side")
    if side is not None and side not in ("left", "right"):
        raise ValueError(f"frame '{name}': invalid side")
    fallback = raw.get("unsupported_fallback")
    if fallback is not None and (not isinstance(fallback, str) or not fallback):
        raise ValueError(f"frame '{name}': invalid unsupported_fallback")
    has_any_axis = any(k in raw and raw[k] is not None for k in ("origin_m", "lateral", "up", "forward"))
    if not has_any_axis:
        if fallback is None:
            raise ValueError(f"frame '{name}': missing frame axes without unsupported_fallback")
        return Frame(name=name, side=side, origin=None, lateral=None, up=None, forward=None,
                     unsupported_fallback=fallback, confidence=0.0)
    origin = position(raw["origin_m"])
    lat = unit_vector(raw["lateral"])
    up = unit_vector(raw["up"])
    fwd = unit_vector(raw["forward"])
    if max(abs(_dot3(lat, up)), abs(_dot3(lat, fwd)), abs(_dot3(up, fwd))) > FRAME_ORTHO_TOL:
        raise ValueError(f"frame '{name}': basis axes are not mutually orthogonal")
    peaks = tuple(position(p) for p in raw.get("distal_peaks_local_m", []))
    bounds_raw = raw.get("foot_local_bounds_m")
    foot_bounds = None
    if bounds_raw is not None:
        if not isinstance(bounds_raw, list) or len(bounds_raw) != 6 or not all(
            type(v) in (float, int) and math.isfinite(v) and abs(v) <= 3 for v in bounds_raw
        ):
            raise ValueError(f"frame '{name}': invalid foot_local_bounds_m")
        foot_bounds = (tuple(float(v) for v in bounds_raw[:3]), tuple(float(v) for v in bounds_raw[3:]))
    conf = raw.get("confidence")
    if conf is not None and (type(conf) not in (float, int) or not math.isfinite(conf)):
        raise ValueError(f"frame '{name}': invalid confidence")
    return Frame(
        name=name,
        side=side,
        origin=origin,
        lateral=lat,
        up=up,
        forward=fwd,
        unsupported_fallback=fallback,
        confidence=None if conf is None else float(conf),
        heel_s_m=raw.get("heel_s_m"),
        toe_s_m=raw.get("toe_s_m"),
        cut_s_m=raw.get("cut_s_m"),
        distal_peaks_local_m=peaks,
        foot_local_bounds_m=foot_bounds,
    )


def obj(data):
    vertices, faces = [], []
    for line in data.decode("utf-8").splitlines():
        words = line.partition("#")[0].split()
        if not words or words[0] == "o":
            continue
        if words[0] == "v" and len(words) == 4:
            vertices.append(position([float(v) for v in words[1:]]))
        elif words[0] == "f" and len(words) == 4:
            faces.append((int(words[1]) - 1, int(words[2]) - 1, int(words[3]) - 1))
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
    return math.sqrt(_norm2_3(cross(_sub3(b, a), _sub3(c, a)))) * .5


def triangle_normal(tri):
    a, b, c = tri
    n = cross(_sub3(b, a), _sub3(c, a))
    length = math.sqrt(_norm2_3(n))
    if length <= DOUBLE_AREA_EPSILON:
        return None
    inv = 1.0 / length
    return (n[0] * inv, n[1] * inv, n[2] * inv)


def triangle_bounds(tri):
    a, b, c = tri
    return (
        (min(a[0], b[0], c[0]), min(a[1], b[1], c[1]), min(a[2], b[2], c[2])),
        (max(a[0], b[0], c[0]), max(a[1], b[1], c[1]), max(a[2], b[2], c[2])),
    )


def box_distance2(p, bounds):
    lo, hi = bounds
    px, py, pz = p
    dx = lo[0] - px if px < lo[0] else (px - hi[0] if px > hi[0] else 0.0)
    dy = lo[1] - py if py < lo[1] else (py - hi[1] if py > hi[1] else 0.0)
    dz = lo[2] - pz if pz < lo[2] else (pz - hi[2] if pz > hi[2] else 0.0)
    return dx * dx + dy * dy + dz * dz


def point_segment2(p, a, b):
    dx, dy, dz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
    px, py, pz = p[0] - a[0], p[1] - a[1], p[2] - a[2]
    denom = dx * dx + dy * dy + dz * dz
    t = (px * dx + py * dy + pz * dz) / denom
    if t < 0.0:
        t = 0.0
    elif t > 1.0:
        t = 1.0
    rx, ry, rz = px - dx * t, py - dy * t, pz - dz * t
    return rx * rx + ry * ry + rz * rz


def point_triangle2(p, tri):
    a, b, c = tri
    ax, ay, az = a
    abx, aby, abz = b[0] - ax, b[1] - ay, b[2] - az
    acx, acy, acz = c[0] - ax, c[1] - ay, c[2] - az
    nx = aby * acz - abz * acy
    ny = abz * acx - abx * acz
    nz = abx * acy - aby * acx
    dx, dy, dz = p[0] - ax, p[1] - ay, p[2] - az
    n2 = nx * nx + ny * ny + nz * nz
    # Area coordinates of the perpendicular projection. If it is outside,
    # the closest point lies on one of the three segments.
    v = (dy * acz - dz * acy) * nx + (dz * acx - dx * acz) * ny + (dx * acy - dy * acx) * nz
    if v >= 0.0:
        w = (aby * dz - abz * dy) * nx + (abz * dx - abx * dz) * ny + (abx * dy - aby * dx) * nz
        if w >= 0.0 and v + w <= n2:
            dn = dx * nx + dy * ny + dz * nz
            return (dn * dn) / n2
    return min(point_segment2(p, a, b), point_segment2(p, b, c), point_segment2(p, c, a))


def ray_box(origin, ray, bounds):
    # All the fixed parity rays are oblique.
    lo, hi = bounds
    ox, oy, oz = origin
    rx, ry, rz = ray
    a0, b0 = (lo[0] - ox) / rx, (hi[0] - ox) / rx
    if a0 > b0:
        a0, b0 = b0, a0
    near = a0 if a0 > 0.0 else 0.0
    far = b0
    if far < near:
        return False
    a1, b1 = (lo[1] - oy) / ry, (hi[1] - oy) / ry
    if a1 > b1:
        a1, b1 = b1, a1
    if a1 > near:
        near = a1
    if b1 < far:
        far = b1
    if far < near:
        return False
    a2, b2 = (lo[2] - oz) / rz, (hi[2] - oz) / rz
    if a2 > b2:
        a2, b2 = b2, a2
    if a2 > near:
        near = a2
    if b2 < far:
        far = b2
    return far >= near


def ray_triangle(origin, ray, tri):
    a, b, c = tri
    ax, ay, az = a
    abx, aby, abz = b[0] - ax, b[1] - ay, b[2] - az
    acx, acy, acz = c[0] - ax, c[1] - ay, c[2] - az
    rx, ry, rz = ray
    qx = ry * acz - rz * acy
    qy = rz * acx - rx * acz
    qz = rx * acy - ry * acx
    det = abx * qx + aby * qy + abz * qz
    if -DOUBLE_AREA_EPSILON <= det <= DOUBLE_AREA_EPSILON:
        return None
    inv_det = 1.0 / det
    sx, sy, sz = origin[0] - ax, origin[1] - ay, origin[2] - az
    u = (sx * qx + sy * qy + sz * qz) * inv_det
    if u < -1e-9:
        return None
    px = sy * abz - sz * aby
    py = sz * abx - sx * abz
    pz = sx * aby - sy * abx
    v = (rx * px + ry * py + rz * pz) * inv_det
    if v < -1e-9:
        return None
    w = 1.0 - u - v
    if w < -1e-9:
        return None
    t = (acx * px + acy * py + acz * pz) * inv_det
    if t <= ON_SURFACE:
        return None
    edge = u if u < v else v
    if w < edge:
        edge = w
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
        self.mesh = mesh
        self.triangles = tuple(mesh.triangle(t) for t in mesh.faces)
        self.areas = tuple(triangle_area(t) for t in self.triangles)
        self.normals = tuple(triangle_normal(t) for t in self.triangles)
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
        yield _add3(_add3(_scale3(a, 1. - u), _scale3(b, u * (1. - v))), _scale3(c, u * v))


def stats_mm(values):
    if not values:
        return None
    values = sorted(values)

    def q(p):
        x = (len(values) - 1) * p
        a, b = math.floor(x), math.ceil(x)
        return 1000 * (values[a] + (x - a) * (values[b] - values[a]))

    return dict(min=q(0), p05=q(.05), p50=q(.5), p95=q(.95), max=q(1))


def empty_direction():
    return {
        "candidate_faces": 0,
        "area_m2": 0.0,
        "sample_count": 0,
        "unsigned_distance_mm": None,
        "signed_known_distance_mm": None,
        "sign_class_counts": {},
        "classified_fraction": None,
        "sample_near_fraction_unsigned": None,
        "sample_inside_fraction_known_only": None,
    }


def selected(surface, lo, hi):
    # Historical region: all three vertices lie strictly inside the box.
    # Partial crossing faces are not clipped and are not sampled.
    return [i for i, tri in enumerate(surface.triangles)
            if surface.areas[i] * 2 > DOUBLE_AREA_EPSILON
            and all(all(l < v < h for v, l, h in zip(point, lo, hi)) for point in tri)]


def parse_normal_sector(raw):
    if raw is None:
        return None
    if not isinstance(raw, dict):
        raise ValueError("normal_sector must be an object or null")
    axis = unit_vector(raw["axis"])
    min_dot = raw["min_dot"]
    if type(min_dot) not in (float, int) or not math.isfinite(min_dot) or not -1.0 <= min_dot <= 1.0:
        raise ValueError("normal_sector.min_dot must be in [-1, 1]")
    return (axis, float(min_dot))


def point_in_box(pt, lo, hi):
    return lo[0] < pt[0] < hi[0] and lo[1] < pt[1] < hi[1] and lo[2] < pt[2] < hi[2]


def selected_local(surface, frame, boxes, selection_rule, normal_sector):
    ids = []
    for i, tri in enumerate(surface.triangles):
        if surface.areas[i] * 2 <= DOUBLE_AREA_EPSILON:
            continue
        if normal_sector is not None:
            n_world = surface.normals[i]
            if n_world is None:
                continue
            # Project right-handed world normal onto local axes so left/right
            # lateral reflection never inverts outward normal orientation.
            n_local = frame.vec_to_local(n_world)
            if _dot3(n_local, normal_sector[0]) < normal_sector[1]:
                continue
        if selection_rule == "all_vertices":
            loc_pts = (frame.to_local(tri[0]), frame.to_local(tri[1]), frame.to_local(tri[2]))
            if any(all(point_in_box(pt, lo, hi) for pt in loc_pts) for lo, hi in boxes):
                ids.append(i)
        else:
            cx = (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0
            cy = (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0
            cz = (tri[0][2] + tri[1][2] + tri[2][2]) / 3.0
            loc_c = frame.to_local((cx, cy, cz))
            if any(point_in_box(loc_c, lo, hi) for lo, hi in boxes):
                ids.append(i)
    return ids


def direction(src, ids, dst, count, near):
    if not ids:
        return empty_direction()
    tags, unsigned, signed = Counter(), [], []
    for p in area_samples(src, ids, count):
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
        ab, ac, d = _sub3(b, a), _sub3(c, a), (x - a[0], 0., z - a[2])
        det = ab[0] * ac[2] - ab[2] * ac[0]
        if abs(det) <= DOUBLE_AREA_EPSILON:
            continue
        u = (d[0] * ac[2] - d[2] * ac[0]) / det
        v = (ab[0] * d[2] - ab[2] * d[0]) / det
        if min(u, v, 1. - u - v) >= -1e-10:
            heights.append(a[1] + u * ab[1] + v * ac[1])
    return max(heights, default=None)


def local_dorsal_height(surface, frame, target_u, target_s, v_window=None):
    # Top envelope along frame.up at local (lateral=target_u, forward=target_s),
    # bounded vertically to the foot neighborhood so seated shins/thighs cannot interfere.
    if v_window is None:
        if frame.foot_local_bounds_m is not None:
            v_lo = frame.foot_local_bounds_m[0][1] - 0.05
            v_hi = frame.foot_local_bounds_m[1][1] + 0.06
        else:
            v_lo, v_hi = -0.25, 0.25
    else:
        v_lo, v_hi = v_window
    heights = []
    for tri in surface.triangles:
        a = frame.to_local(tri[0])
        b = frame.to_local(tri[1])
        c = frame.to_local(tri[2])
        if max(a[0], b[0], c[0]) < target_u - 1e-9 or min(a[0], b[0], c[0]) > target_u + 1e-9:
            continue
        if max(a[2], b[2], c[2]) < target_s - 1e-9 or min(a[2], b[2], c[2]) > target_s + 1e-9:
            continue
        ab_u, ab_s = b[0] - a[0], b[2] - a[2]
        ac_u, ac_s = c[0] - a[0], c[2] - a[2]
        det = ab_u * ac_s - ab_s * ac_u
        if abs(det) <= DOUBLE_AREA_EPSILON:
            continue
        du, ds = target_u - a[0], target_s - a[2]
        bw = (du * ac_s - ds * ac_u) / det
        cw = (ab_u * ds - ab_s * du) / det
        if min(bw, cw, 1.0 - bw - cw) >= -1e-10:
            v_val = a[1] + bw * (b[1] - a[1]) + cw * (c[1] - a[1])
            if v_lo <= v_val <= v_hi:
                heights.append(v_val)
    return max(heights, default=None)


BRIDGE_STATIONS = (0.25, 0.375, 0.5, 0.625, 0.75)


def measure_span_bridges(body, sock, frame, chords_raw):
    if not isinstance(chords_raw, (list, tuple)) or not 1 <= len(chords_raw) <= 16:
        raise ValueError("declare 1..16 inter-toe bridge chords")
    chords = []
    worst_vs_chord = None
    for chord in chords_raw:
        if not isinstance(chord, (list, tuple)) or len(chord) != 2:
            raise ValueError("each span bridge chord must be [peak_a_local_m, peak_b_local_m]")
        pa, pb = position(chord[0]), position(chord[1])
        if pa[0] == pb[0]:
            raise ValueError("inter-toe bridge chord must span the lateral axis")
        mid = tuple(0.5 * (x + y) for x, y in zip(pa, pb))
        body_mid = local_dorsal_height(body, frame, mid[0], mid[2])
        sock_mid = local_dorsal_height(sock, frame, mid[0], mid[2])
        station_deltas = []
        for t in BRIDGE_STATIONS:
            su = pa[0] + t * (pb[0] - pa[0])
            sv = pa[1] + t * (pb[1] - pa[1])
            ss = pa[2] + t * (pb[2] - pa[2])
            s_h = local_dorsal_height(sock, frame, su, ss)
            if s_h is not None:
                station_deltas.append((s_h - sv) * 1000.0)
        min_delta = min(station_deltas) if station_deltas else None
        if min_delta is not None:
            worst_vs_chord = min_delta if worst_vs_chord is None else min(worst_vs_chord, min_delta)
        chords.append({
            "peak_a_local_m": list(pa),
            "peak_b_local_m": list(pb),
            "chord_mid_local_m": list(mid),
            "chord_mid_up_mm": mid[1] * 1000.0,
            "body_mid_up_mm": None if body_mid is None else body_mid * 1000.0,
            "stocking_mid_up_mm": None if sock_mid is None else sock_mid * 1000.0,
            "stocking_vs_chord_mid_up_mm": None if sock_mid is None else (sock_mid - mid[1]) * 1000.0,
            "stocking_over_body_mid_up_mm": (
                None if sock_mid is None or body_mid is None else (sock_mid - body_mid) * 1000.0
            ),
            "stocking_stations_sampled": len(station_deltas),
            "min_stocking_vs_chord_up_mm": min_delta,
        })
    return {
        "chord_count": len(chords),
        "stations_per_chord": len(BRIDGE_STATIONS),
        "min_stocking_vs_chord_up_mm": worst_vs_chord,
        "chords": chords,
    }


def parse_local_boxes(region):
    if "local_boxes" in region and region["local_boxes"] is not None:
        raw_boxes = region["local_boxes"]
        if not isinstance(raw_boxes, list) or not raw_boxes:
            raise ValueError("local_boxes must be a non-empty list")
        boxes = []
        for entry in raw_boxes:
            lo, hi = position(entry["min"]), position(entry["max"])
            if any(a >= b for a, b in zip(lo, hi)):
                raise ValueError("invalid local box bounds")
            boxes.append((lo, hi))
        return boxes
    lo, hi = position(region["local_min"]), position(region["local_max"])
    if any(a >= b for a, b in zip(lo, hi)):
        raise ValueError("invalid local box bounds")
    return [(lo, hi)]


def analyze_surfaces(body, sock, config, samples, near_mm):
    if type(samples) is not int or not 32 <= samples <= 8192 or not .01 <= near_mm <= 30:
        raise ValueError("samples must be 32..8192 and near threshold .01..30 mm")
    if not isinstance(config, dict) or type(config.get("schema")) is not int:
        raise ValueError("expected diagnostic region schema 1 or 2, m")
    schema = config["schema"]
    if schema not in (1, 2) or config.get("units") != "m":
        raise ValueError("expected diagnostic region schema 1 or 2, m")
    regions = config["regions"]
    probes = config.get("dorsal_probes", [])
    max_regions = 24 if schema == 1 else 32
    max_budget = 32768 if schema == 1 else 65536
    if not isinstance(regions, list) or not 1 <= len(regions) <= max_regions:
        raise ValueError(f"declare 1..{max_regions} measurement regions")
    if samples * len(regions) > max_budget:
        raise ValueError("combined diagnostic sample budget exceeds limit")
    if not isinstance(probes, list) or len(probes) > 64:
        raise ValueError("declare at most 64 dorsal section probes")

    frames = {}
    if schema == 2:
        raw_frames = config.get("frames", {})
        if not isinstance(raw_frames, dict):
            raise ValueError("schema 2 frames must be an object")
        for fname, fval in raw_frames.items():
            if not isinstance(fname, str) or not fname:
                raise ValueError("frame key must be non-empty string")
            frames[fname] = parse_frame(fname, fval)

    def forward_world(surface, ids):
        return max((p[2] for i in ids for p in surface.triangles[i]), default=None)

    def forward_local(surface, ids, frame):
        return max((frame.to_local(p)[2] for i in ids for p in surface.triangles[i]), default=None)

    result = {
        "schema": schema,
        "distance_units": "mm",
        "sample_near_threshold_mm": near_mm,
        "sample_near_semantics": "unsigned geometric proximity, not physical contact",
        "sign_semantics": "inside/outside target; reverse inside is not penetration",
        "topology": {"body": body.audit, "stocking": sock.audit},
        "regions": {},
        "dorsal_probes": {},
    }
    if schema == 2:
        for meta_key in ("fixture", "source_obj", "pose", "pose_preset", "contact_mode"):
            if meta_key in config:
                result[meta_key] = config[meta_key]
        result["frames"] = {
            fname: {
                "side": fr.side,
                "has_axes": fr.has_axes,
                "confidence": fr.confidence,
                "unsupported_fallback": fr.unsupported_fallback,
                "heel_s_m": fr.heel_s_m,
                "toe_s_m": fr.toe_s_m,
                "cut_s_m": fr.cut_s_m,
                "distal_peak_count": len(fr.distal_peaks_local_m),
            }
            for fname, fr in frames.items()
        }

    for region in regions:
        if not isinstance(region, dict):
            raise ValueError("region entry must be an object")
        label = region["name"]
        if not isinstance(label, str) or not label or label in result["regions"]:
            raise ValueError("invalid or duplicated diagnostic region")

        if schema == 1:
            lo, hi = position(region["min"]), position(region["max"])
            if any(a >= b for a, b in zip(lo, hi)):
                raise ValueError("invalid or duplicated diagnostic region")
            sb, bb = selected(sock, lo, hi), selected(body, lo, hi)
            legacy = [body.distance(tuple(statistics.mean(c) for c in zip(*sock.triangles[i])))
                      for i in sb]
            sock_z, body_z = forward_world(sock, sb), forward_world(body, bb)
            result["regions"][label] = {
                "region_bounds_m": [lo, hi],
                "legacy_unweighted_stocking_face_centroids_mm": stats_mm(legacy),
                "stocking_forward_tip_delta_mm": (
                    (sock_z - body_z) * 1000 if sock_z is not None and body_z is not None else None
                ),
                "stocking_to_body": direction(sock, sb, body, samples, near_mm / 1000),
                "body_to_stocking": direction(body, bb, sock, samples, near_mm / 1000),
            }
            continue

        kind = region.get("kind", "world_aabb")
        role = region.get("subregion_role", "legacy_band")
        if role not in VALID_SUBREGION_ROLES:
            raise ValueError(f"region '{label}': invalid subregion_role '{role}'")
        span_allowed = bool(region.get("span_suspension_allowed", role == "span_suspension_allowed"))
        unsupported = region.get("unsupported_reason")
        if unsupported is not None and (not isinstance(unsupported, str) or not unsupported):
            raise ValueError(f"region '{label}': unsupported_reason must be non-empty string or null")
        side = region.get("side")
        subregion = region.get("subregion")

        if kind == "unsupported" or unsupported is not None:
            result["regions"][label] = {
                "kind": "unsupported",
                "frame": region.get("frame"),
                "side": side,
                "subregion": subregion,
                "subregion_role": role,
                "span_suspension_allowed": span_allowed,
                "unsupported_reason": unsupported or "UnsupportedRegion",
                "selection_rule": None,
                "legacy_unweighted_stocking_face_centroids_mm": None,
                "stocking_forward_tip_delta_mm": None,
                "stocking_to_body": empty_direction(),
                "body_to_stocking": empty_direction(),
            }
            continue

        if kind == "world_aabb":
            lo, hi = position(region["min"]), position(region["max"])
            if any(a >= b for a, b in zip(lo, hi)):
                raise ValueError(f"region '{label}': invalid world_aabb bounds")
            sb, bb = selected(sock, lo, hi), selected(body, lo, hi)
            legacy = [body.distance(tuple(statistics.mean(c) for c in zip(*sock.triangles[i])))
                      for i in sb]
            sock_z, body_z = forward_world(sock, sb), forward_world(body, bb)
            result["regions"][label] = {
                "kind": "world_aabb",
                "frame": None,
                "side": side,
                "subregion": subregion,
                "subregion_role": role,
                "span_suspension_allowed": span_allowed,
                "unsupported_reason": None,
                "selection_rule": "all_vertices",
                "region_bounds_m": [lo, hi],
                "legacy_unweighted_stocking_face_centroids_mm": stats_mm(legacy),
                "stocking_forward_tip_delta_mm": (
                    (sock_z - body_z) * 1000 if sock_z is not None and body_z is not None else None
                ),
                "stocking_to_body": direction(sock, sb, body, samples, near_mm / 1000),
                "body_to_stocking": direction(body, bb, sock, samples, near_mm / 1000),
            }
        elif kind == "local_box":
            fname = region.get("frame")
            if fname not in frames or not frames[fname].has_axes:
                raise ValueError(f"region '{label}': local_box requires a valid oriented frame")
            frame = frames[fname]
            boxes = parse_local_boxes(region)
            sel_rule = region.get("selection_rule", "centroid")
            if sel_rule not in VALID_SELECTION_RULES:
                raise ValueError(f"region '{label}': invalid selection_rule '{sel_rule}'")
            sector = parse_normal_sector(region.get("normal_sector"))
            sb = selected_local(sock, frame, boxes, sel_rule, sector)
            bb = selected_local(body, frame, boxes, sel_rule, sector)
            legacy = [body.distance(tuple(statistics.mean(c) for c in zip(*sock.triangles[i])))
                      for i in sb]
            sock_s, body_s = forward_local(sock, sb, frame), forward_local(body, bb, frame)
            entry = {
                "kind": "local_box",
                "frame": fname,
                "side": side if side is not None else frame.side,
                "subregion": subregion,
                "subregion_role": role,
                "span_suspension_allowed": span_allowed,
                "unsupported_reason": None,
                "selection_rule": sel_rule,
                "local_boxes_m": [[list(lo), list(hi)] for lo, hi in boxes],
                "normal_sector": None if sector is None else {
                    "axis": list(sector[0]),
                    "min_dot": sector[1],
                },
                "legacy_unweighted_stocking_face_centroids_mm": stats_mm(legacy),
                "stocking_forward_tip_delta_mm": (
                    (sock_s - body_s) * 1000 if sock_s is not None and body_s is not None else None
                ),
                "stocking_to_body": direction(sock, sb, body, samples, near_mm / 1000),
                "body_to_stocking": direction(body, bb, sock, samples, near_mm / 1000),
            }
            if "span_suspension_rationale" in region:
                entry["span_suspension_rationale"] = region["span_suspension_rationale"]
            if "span_bridge_chords_local_m" in region and region["span_bridge_chords_local_m"]:
                entry["span_bridge_metrics"] = measure_span_bridges(
                    body, sock, frame, region["span_bridge_chords_local_m"]
                )
            result["regions"][label] = entry
        else:
            raise ValueError(f"region '{label}': unknown region kind '{kind}'")

    for probe in probes:
        label = probe["name"]
        if not isinstance(label, str) or not label or label in result["dorsal_probes"]:
            raise ValueError("invalid or duplicated section probe")
        if schema == 2 and "frame" in probe and probe["frame"] is not None:
            fname = probe["frame"]
            if fname not in frames or not frames[fname].has_axes:
                raise ValueError(f"probe '{label}': invalid frame '{fname}'")
            lu, _, ls = position((probe["local_lateral_m"], 0.0, probe["local_forward_m"]))
            b = local_dorsal_height(body, frames[fname], lu, ls)
            s = local_dorsal_height(sock, frames[fname], lu, ls)
            result["dorsal_probes"][label] = {
                "frame": fname,
                "local_lateral_mm": 1000.0 * lu,
                "local_forward_mm": 1000.0 * ls,
                "body_up_mm": None if b is None else 1000.0 * b,
                "stocking_up_mm": None if s is None else 1000.0 * s,
                "delta_up_mm": None if b is None or s is None else 1000.0 * (s - b),
            }
        else:
            x, _, z = position((probe["x_m"], 0., probe["z_m"]))
            b, s = dorsal_height(body, x, z), dorsal_height(sock, x, z)
            result["dorsal_probes"][label] = {
                "body_y_mm": None if b is None else 1000 * b,
                "stocking_y_mm": None if s is None else 1000 * s,
            }
    return result


def analyze(body, sock, config, samples, near_mm):
    return analyze_surfaces(Surface(body), Surface(sock), config, samples, near_mm)


# ---------------------------------------------------------------------------
# Deterministic standalone SVG contour overlays (foot-local top, side,
# transverse and sagittal cross-sections comparing body vs stocking shells).
# ---------------------------------------------------------------------------

def _local_roi_triangles(surface, frame, pad=0.045):
    if frame.foot_local_bounds_m is not None:
        lo, hi = frame.foot_local_bounds_m
        b_lo = (lo[0] - pad, lo[1] - pad, lo[2] - pad)
        b_hi = (hi[0] + pad, hi[1] + pad, hi[2] + pad)
    else:
        b_lo, b_hi = (-0.20, -0.20, -0.20), (0.20, 0.20, 0.30)
    tris = []
    for i, tri in enumerate(surface.triangles):
        n_w = surface.normals[i]
        if n_w is None:
            continue
        loc = (frame.to_local(tri[0]), frame.to_local(tri[1]), frame.to_local(tri[2]))
        cx = (loc[0][0] + loc[1][0] + loc[2][0]) / 3.0
        cy = (loc[0][1] + loc[1][1] + loc[2][1]) / 3.0
        cz = (loc[0][2] + loc[1][2] + loc[2][2]) / 3.0
        if point_in_box((cx, cy, cz), b_lo, b_hi):
            tris.append((loc, frame.vec_to_local(n_w)))
    return tris


def _silhouette_segments(local_tris, view_axis, x_axis, y_axis):
    # Weld exact local coordinates to detect silhouette edges (front/back sign change)
    # and boundary edges; sort deterministically for byte-identical SVG output.
    def qpt(p):
        return (round(p[0], 7), round(p[1], 7), round(p[2], 7))

    edges = defaultdict(list)
    coords = {}
    for loc, n_loc in local_tris:
        nd = n_loc[view_axis]
        keys = [qpt(p) for p in loc]
        for k, p in zip(keys, loc):
            coords.setdefault(k, (p[x_axis], p[y_axis]))
        for a_k, b_k in ((keys[0], keys[1]), (keys[1], keys[2]), (keys[2], keys[0])):
            if a_k == b_k:
                continue
            ek = (a_k, b_k) if a_k < b_k else (b_k, a_k)
            edges[ek].append(nd)

    segs = []
    for (ka, kb), dots in edges.items():
        is_boundary = len(dots) == 1
        is_sil = len(dots) >= 2 and min(dots) <= 0.0 <= max(dots) and (min(dots) < 0.0 or max(dots) > 0.0)
        if is_boundary or is_sil:
            pa, pb = coords[ka], coords[kb]
            if (pa[0] - pb[0]) ** 2 + (pa[1] - pb[1]) ** 2 > 1e-12:
                segs.append((pa, pb) if pa < pb else (pb, pa))
    segs.sort()
    return segs


def _slice_segments(local_tris, plane_axis, plane_val, x_axis, y_axis):
    segs = []
    for loc, _ in local_tris:
        d = [p[plane_axis] - plane_val for p in loc]
        if all(v > 0.0 for v in d) or all(v < 0.0 for v in d):
            continue
        pts = []
        for idx_a, idx_b in ((0, 1), (1, 2), (2, 0)):
            da, db = d[idx_a], d[idx_b]
            pa, pb = loc[idx_a], loc[idx_b]
            if da == 0.0:
                pts.append((pa[x_axis], pa[y_axis]))
            elif (da < 0.0 < db) or (db < 0.0 < da):
                t = da / (da - db)
                px = pa[x_axis] + t * (pb[x_axis] - pa[x_axis])
                py = pa[y_axis] + t * (pb[y_axis] - pa[y_axis])
                pts.append((px, py))
        uniq = []
        for pt in pts:
            if not any((pt[0] - q[0]) ** 2 + (pt[1] - q[1]) ** 2 <= 1e-14 for q in uniq):
                uniq.append(pt)
        if len(uniq) == 2:
            pa, pb = uniq[0], uniq[1]
            segs.append((pa, pb) if pa < pb else (pb, pa))
    segs.sort()
    return segs


def _svg_path_d(segs, map_pt):
    parts = []
    for pa, pb in segs:
        x0, y0 = map_pt(pa)
        x1, y1 = map_pt(pb)
        parts.append(f"M{x0:.2f},{y0:.2f}L{x1:.2f},{y1:.2f}")
    return "".join(parts)


def _render_panel(
    title,
    x_label,
    y_label,
    panel_rect,
    body_segs,
    sock_segs,
    extra_body_segs=(),
    extra_sock_segs=(),
    guide_x=None,
    guide_y=None,
    markers=(),
):
    px, py, pw, ph = panel_rect
    pad_l, pad_r, pad_t, pad_b = 46.0, 16.0, 32.0, 34.0
    ix, iy = px + pad_l, py + pad_t
    iw, ih = pw - pad_l - pad_r, ph - pad_t - pad_b

    all_pts = [pt for seg_list in (body_segs, sock_segs, extra_body_segs, extra_sock_segs)
               for seg in seg_list for pt in seg]
    all_pts.extend(m[0] for m in markers)
    if all_pts:
        x0 = min(p[0] for p in all_pts)
        x1 = max(p[0] for p in all_pts)
        y0 = min(p[1] for p in all_pts)
        y1 = max(p[1] for p in all_pts)
    else:
        x0, x1, y0, y1 = -0.05, 0.05, -0.05, 0.05
    span_x = max(x1 - x0, 0.02)
    span_y = max(y1 - y0, 0.02)
    scale_px = min(iw / (span_x * 1.15), ih / (span_y * 1.15))
    cx, cy = 0.5 * (x0 + x1), 0.5 * (y0 + y1)

    def map_pt(pt):
        sx = ix + 0.5 * iw + (pt[0] - cx) * scale_px
        sy = iy + 0.5 * ih - (pt[1] - cy) * scale_px
        return (sx, sy)

    lines = [
        f'<rect x="{px:.1f}" y="{py:.1f}" width="{pw:.1f}" height="{ph:.1f}" '
        f'fill="#ffffff" stroke="#cbd5e0" stroke-width="1"/>',
        f'<text x="{px + 12:.1f}" y="{py + 20:.1f}" font-size="13" font-weight="600" '
        f'fill="#1a202c">{xml_escape(title)}</text>',
        f'<rect x="{ix:.1f}" y="{iy:.1f}" width="{iw:.1f}" height="{ih:.1f}" '
        f'fill="#f8fafc" stroke="#e2e8f0" stroke-width="1"/>',
    ]
    if guide_x is not None and x0 - 0.05 <= guide_x <= x1 + 0.05:
        gx, _ = map_pt((guide_x, cy))
        lines.append(
            f'<line x1="{gx:.2f}" y1="{iy:.2f}" x2="{gx:.2f}" y2="{iy + ih:.2f}" '
            f'stroke="#2f855a" stroke-width="1.2" stroke-dasharray="4,3"/>'
        )
    if guide_y is not None and y0 - 0.05 <= guide_y <= y1 + 0.05:
        _, gy = map_pt((cx, guide_y))
        lines.append(
            f'<line x1="{ix:.2f}" y1="{gy:.2f}" x2="{ix + iw:.2f}" y2="{gy:.2f}" '
            f'stroke="#2f855a" stroke-width="1.2" stroke-dasharray="4,3"/>'
        )
    for segs, color, width, dash in (
        (extra_body_segs, "#63b3ed", 1.1, "3,2"),
        (extra_sock_segs, "#f6ad55", 1.1, "3,2"),
        (body_segs, "#2b6cb0", 1.5, None),
        (sock_segs, "#dd6b20", 1.5, None),
    ):
        d = _svg_path_d(segs, map_pt)
        if d:
            dash_attr = f' stroke-dasharray="{dash}"' if dash else ""
            lines.append(
                f'<path d="{d}" fill="none" stroke="{color}" stroke-width="{width}"'
                f' stroke-linecap="round"{dash_attr}/>'
            )
    for pt, color in markers:
        mx, my = map_pt(pt)
        lines.append(f'<circle cx="{mx:.2f}" cy="{my:.2f}" r="3.2" fill="{color}"/>')

    # 20 mm scale bar in bottom-right of plot area.
    bar_px = 0.02 * scale_px
    if 12.0 <= bar_px <= iw * 0.6:
        bx1 = ix + iw - 10.0
        bx0 = bx1 - bar_px
        by = iy + ih - 10.0
        lines.append(
            f'<line x1="{bx0:.2f}" y1="{by:.2f}" x2="{bx1:.2f}" y2="{by:.2f}" '
            f'stroke="#4a5568" stroke-width="2"/>'
            f'<text x="{0.5 * (bx0 + bx1):.2f}" y="{by - 4:.2f}" font-size="10" '
            f'text-anchor="middle" fill="#4a5568">20 mm</text>'
        )
    lines.append(
        f'<text x="{ix + 0.5 * iw:.1f}" y="{py + ph - 9:.1f}" font-size="11" '
        f'text-anchor="middle" fill="#4a5568">{xml_escape(x_label)}</text>'
    )
    lines.append(
        f'<text x="{px + 14:.1f}" y="{iy + 0.5 * ih:.1f}" font-size="11" '
        f'text-anchor="middle" fill="#4a5568" '
        f'transform="rotate(-90 {px + 14:.1f} {iy + 0.5 * ih:.1f})">{xml_escape(y_label)}</text>'
    )
    return "\n".join(lines)


def _render_frame_svg(body, sock, frame, section_spec, report_meta, region_summary):
    body_tris = _local_roi_triangles(body, frame)
    sock_tris = _local_roi_triangles(sock, frame)

    top_b = _silhouette_segments(body_tris, view_axis=1, x_axis=0, y_axis=2)
    top_s = _silhouette_segments(sock_tris, view_axis=1, x_axis=0, y_axis=2)
    side_b = _silhouette_segments(body_tris, view_axis=0, x_axis=2, y_axis=1)
    side_s = _silhouette_segments(sock_tris, view_axis=0, x_axis=2, y_axis=1)

    if section_spec is None:
        s_cut = frame.cut_s_m if frame.cut_s_m is not None else 0.10
        s_distal = (
            0.5 * (s_cut + frame.toe_s_m)
            if frame.toe_s_m is not None
            else s_cut + 0.03
        )
        u_sag = frame.distal_peaks_local_m[0][0] if frame.distal_peaks_local_m else 0.0
    else:
        s_cut = float(section_spec["transverse_cut_s_m"])
        s_distal = float(section_spec["transverse_distal_s_m"])
        u_sag = float(section_spec["sagittal_u_m"])

    tr_cut_b = _slice_segments(body_tris, plane_axis=2, plane_val=s_cut, x_axis=0, y_axis=1)
    tr_cut_s = _slice_segments(sock_tris, plane_axis=2, plane_val=s_cut, x_axis=0, y_axis=1)
    tr_dist_b = _slice_segments(body_tris, plane_axis=2, plane_val=s_distal, x_axis=0, y_axis=1)
    tr_dist_s = _slice_segments(sock_tris, plane_axis=2, plane_val=s_distal, x_axis=0, y_axis=1)
    sag_b = _slice_segments(body_tris, plane_axis=0, plane_val=u_sag, x_axis=2, y_axis=1)
    sag_s = _slice_segments(sock_tris, plane_axis=0, plane_val=u_sag, x_axis=2, y_axis=1)

    peak_top = [((p[0], p[2]), "#805ad5") for p in frame.distal_peaks_local_m]
    peak_side = [((p[2], p[1]), "#805ad5") for p in frame.distal_peaks_local_m]

    status = (
        f"fallback: {frame.unsupported_fallback}"
        if frame.unsupported_fallback
        else f"supported (conf={frame.confidence:.3f})"
        if frame.confidence is not None
        else "world-frame"
    )
    header = (
        f"{report_meta} | frame={frame.name} | {status} | {region_summary}"
    )

    panels = [
        _render_panel(
            "Top View (lateral u vs forward s)",
            "lateral u (m; +lateral / -medial)",
            "forward s (m)",
            (20, 48, 470, 330),
            top_b,
            top_s,
            guide_y=s_cut,
            markers=peak_top,
        ),
        _render_panel(
            "Side View (forward s vs up v)",
            "forward s (m)",
            "up v (m)",
            (510, 48, 470, 330),
            side_b,
            side_s,
            guide_x=s_cut,
            markers=peak_side,
        ),
        _render_panel(
            f"Transverse Sections (solid s={s_distal*1000:.1f} mm, dashed s={s_cut*1000:.1f} mm)",
            "lateral u (m)",
            "up v (m)",
            (20, 394, 470, 330),
            tr_dist_b,
            tr_dist_s,
            extra_body_segs=tr_cut_b,
            extra_sock_segs=tr_cut_s,
        ),
        _render_panel(
            f"Sagittal Section (u={u_sag*1000:.1f} mm)",
            "forward s (m)",
            "up v (m)",
            (510, 394, 470, 330),
            sag_b,
            sag_s,
            guide_x=s_cut,
        ),
    ]
    return "\n".join([
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="760" viewBox="0 0 1000 760">',
        '<rect width="1000" height="760" fill="#f7fafc"/>',
        '<g font-family="system-ui,-apple-system,sans-serif">',
        f'<text x="20" y="28" font-size="14" font-weight="700" fill="#1a202c">{xml_escape(header)}</text>',
        *panels,
        '<text x="20" y="746" font-size="11" fill="#4a5568">'
        'Blue: body shell | Orange: stocking shell | Dashed green: cut plane s_cut | '
        'Purple dots: #117 distal peak witnesses (diagnostic contour overlay, uncalibrated).</text>',
        "</g>",
        "</svg>",
        "",
    ])


def write_contour_svgs(body, sock, config, report, svg_dir):
    svg_dir = Path(svg_dir)
    schema = config["schema"]
    names = config.get("frames", {}) if schema == 2 else [
        region["name"] for region in config["regions"]
    ]
    if any(not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}", name)
           for name in names):
        raise ValueError("SVG frame and region names must be safe filename components")
    if len({name.casefold() for name in names}) != len(names):
        raise ValueError("SVG names collide on case-insensitive filesystems")
    section_planes = config.get("section_planes", {}) if schema == 2 else {}
    meta = f"fixture={config.get('fixture', 'custom')} pose={config.get('pose', 'unknown')}"
    written = []

    frame_items = []
    if schema == 2:
        for fname, raw in config.get("frames", {}).items():
            fr = parse_frame(fname, raw)
            if fr.has_axes:
                frame_items.append((fname, fr, section_planes.get(fname)))
    else:
        for region in config["regions"]:
            lo, hi = position(region["min"]), position(region["max"])
            origin = tuple(0.5 * (a + b) for a, b in zip(lo, hi))
            half = tuple(min(0.5 * (b - a), 0.25) for a, b in zip(lo, hi))
            fr = Frame(
                name=region["name"],
                side=None,
                origin=origin,
                lateral=(1.0, 0.0, 0.0),
                up=(0.0, 1.0, 0.0),
                forward=(0.0, 0.0, 1.0),
                foot_local_bounds_m=(tuple(-h for h in half), half),
                cut_s_m=0.0,
                toe_s_m=half[2] * 0.5,
            )
            frame_items.append((region["name"], fr, None))

    svg_dir.mkdir(exist_ok=False)
    for fname, fr, sec_spec in frame_items:
        legacy_key = f"{fname}_forefoot" if f"{fname}_forefoot" in report["regions"] else fname
        r_data = report["regions"].get(legacy_key)
        if r_data and r_data["stocking_to_body"]["unsigned_distance_mm"] is not None:
            st = r_data["stocking_to_body"]["unsigned_distance_mm"]
            ins = r_data["stocking_to_body"]["sign_class_counts"].get("inside", 0)
            summary = f"{legacy_key}: p50={st['p50']:.2f}mm p95={st['p95']:.2f}mm inside={ins}"
        else:
            summary = f"{legacy_key}: no samples"
        svg_text = _render_frame_svg(body, sock, fr, sec_spec, meta, summary)
        out_name = f"{fname}_contours.svg"
        with (svg_dir / out_name).open("x", encoding="utf-8") as stream:
            stream.write(svg_text)
        written.append(out_name)
    return written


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
    parser.add_argument("--svg-dir", type=Path, default=None)
    args = parser.parse_args()
    try:
        body_bytes = source(args.body)
        sock_bytes = source(args.stocking)
        region_bytes = source(args.regions, 256 << 10)
        lineage = {
            "body_obj_sha256": bind_digest(body_bytes, args.body_sha256),
            "stocking_obj_sha256": bind_digest(sock_bytes, args.stocking_sha256),
            "region_manifest_sha256": bind_digest(region_bytes, args.regions_sha256),
        }
        config = json.loads(region_bytes)
        body_surf, sock_surf = Surface(obj(body_bytes)), Surface(obj(sock_bytes))
        report = analyze_surfaces(body_surf, sock_surf, config, args.samples, args.near_mm)
        report["input_lineage"] = lineage
        if args.svg_dir is not None:
            report["svg_outputs"] = write_contour_svgs(
                body_surf, sock_surf, config, report, args.svg_dir
            )
        with args.output.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True, allow_nan=False)
            stream.write("\n")
    except (KeyError, TypeError, ValueError, OSError, OverflowError) as error:
        parser.exit(2, f"toe gap diagnostic: {error}\n")


if __name__ == "__main__":
    main()
