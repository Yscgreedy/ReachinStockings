"""Bounded Blender LOD0 static-body vertex screen in the source's metric frame."""

from __future__ import annotations

from collections import Counter
from dataclasses import asdict, dataclass
import math

from mathutils import Vector
from mathutils.bvhtree import BVHTree


DEPTH_M = 0.00015  # Nominal diagnostic threshold, not a calibrated fit tolerance.
MAX_VERTICES = 50_000
MAX_TRIANGLES = 100_000
_MAX_RAY_HITS = 48
_RAY_DIRECTIONS = tuple(Vector(v).normalized() for v in (
    (1.0, 0.311, 0.619), (-0.227, 1.0, -0.549), (0.493, -0.267, 1.0),
    (-0.781, -0.523, 1.0), (0.347, -1.0, -0.823),
))


@dataclass(frozen=True)
class FitScreen:
    status: str
    vertex_count: int = 0
    deep_vertices: int = 0
    ambiguous_vertices: int = 0
    near_surface_vertices: int = 0
    deepest_m: float = 0.0
    numeric_margin_m: float = 0.0
    reason: str = ""

    def receipt(self) -> dict:
        return {
            "method": "closed_body_lod0_vertex_parity_v1",
            "depth_threshold_m": DEPTH_M,
            **asdict(self),
        }

    def summary(self) -> str:
        if self.status == "unavailable":
            return f"Static fit not checked: {self.reason}"
        if self.deep_vertices:
            return (
                f"Static fit: {self.deep_vertices} LOD0 vertices inside by body ray parity "
                f"(>{DEPTH_M * 1000:g} mm + numeric margin; max {self.deepest_m * 1000:.2f} mm)"
            )
        if self.ambiguous_vertices:
            return f"Static fit inconclusive: {self.ambiguous_vertices} ambiguous LOD0 vertices"
        return "Static fit screen: no deep LOD0 vertices found"


def selected_input_exclusion(source, *, selected_as_supplied: bool) -> str:
    """The generator reads raw Blender mesh data, not an evaluated modifier stack."""
    if source is None or not selected_as_supplied:
        return "requires a selected static body with Preview Indentation disabled"
    if any(m.show_viewport or m.show_render for m in source.modifiers):
        return "apply the intended geometry to a static body copy before checking"
    keys = source.data.shape_keys
    if keys and (not keys.use_relative
                 or (source.show_only_shape_key and source.active_shape_key_index > 0)
                 or any(
        key.value != 0.0 and not key.mute for key in list(keys.key_blocks)[1:]
    )):
        return "bake active shape keys to a static body copy before checking"
    return ""


def _closed_connected_faces(flat_indices, vertices):
    if len(flat_indices) < 12 or len(flat_indices) % 3:
        return None
    faces = []
    signs = Counter()
    counts = Counter()
    fans = [{} for _ in vertices]
    for i in range(0, len(flat_indices), 3):
        a, b, c = flat_indices[i:i + 3]
        if len({a, b, c}) != 3 or not all(0 <= j < len(vertices) for j in (a, b, c)):
            return None
        if (vertices[b] - vertices[a]).cross(vertices[c] - vertices[a]).length_squared == 0:
            return None
        faces.append((a, b, c))
        for v, j, k in ((a, b, c), (b, c, a), (c, a, b)):
            edge = (v, j) if v < j else (j, v)
            counts[edge] += 1
            signs[edge] += 1 if v < j else -1
            if j in fans[v]:
                return None
            fans[v][j] = k
    if any(count != 2 or signs[edge] for edge, count in counts.items()):
        return None
    # An edge-only manifold check still admits two surface fans touching at
    # one vertex. Each vertex must have one cyclic link, not two disjoint fans.
    for fan in fans:
        if len(fan) < 3:
            return None
        start = cursor = next(iter(fan))
        for i in range(len(fan)):
            cursor = fan.get(cursor)
            if cursor is None or cursor == start:
                break
        if cursor != start or i + 1 != len(fan):
            return None
    reached = {0}
    stack = [0]
    while stack:
        i = stack.pop()
        for j in fans[i].keys() - reached:
            reached.add(j)
            stack.append(j)
    return faces if len(reached) == len(vertices) else None


def _ray_vote(tree, p, direction, vertices, faces, far, epsilon):
    hits = 0
    prior_crossing = 0.0
    travelled = 0.0
    while hits < _MAX_RAY_HITS and travelled < far:
        origin = p + direction * travelled
        hit, normal, face, distance = tree.ray_cast(origin, direction, far - travelled)
        if face is None:
            return bool(hits % 2)
        if hit is None or normal is None or distance is None or not math.isfinite(distance) or distance <= epsilon:
            return None
        crossing = normal.dot(direction)
        if abs(crossing) < 1e-4 or crossing * prior_crossing > 0:
            return None
        a, b, c = (vertices[i] for i in faces[face])
        for u, v in ((a, b), (b, c), (c, a)):
            edge = v - u
            if (hit - u).cross(edge).length <= 4.0 * epsilon * edge.length:
                return None  # Reject shared-edge/vertex rays rather than count twice.
        hits += 1
        prior_crossing = crossing
        travelled += distance + epsilon
    return None


def inspect(flat_body, flat_indices, garment_vertices) -> FitScreen:
    """Screen for deep vertex samples using distance + agreed ray parity.

    No claim is made about unsampled triangle interiors, self intersections in
    the source, clearance, any other LOD/pose, or contact forces.
    """
    count = len(garment_vertices)
    if (len(flat_body) < 12 or len(flat_body) % 3 or len(flat_body) // 3 > MAX_VERTICES
            or len(flat_indices) > 3 * MAX_TRIANGLES or not 0 < count <= MAX_VERTICES
            or not all(math.isfinite(x) and abs(x) < 100.0 for x in flat_body)
            or not all(math.isfinite(x) and abs(x) < 100.0 for p in garment_vertices for x in p)):
        return FitScreen("unavailable", vertex_count=count, reason="invalid geometry or screen budget exceeded")

    vertices = [Vector(flat_body[i:i + 3]) for i in range(0, len(flat_body), 3)]
    faces = _closed_connected_faces(flat_indices, vertices)
    if not faces:
        return FitScreen("unavailable", vertex_count=count,
                         reason="source must be one closed, consistently wound triangle shell")
    lo = tuple(min(v[axis] for v in vertices) for axis in range(3))
    hi = tuple(max(v[axis] for v in vertices) for axis in range(3))
    extent = math.dist(lo, hi)
    # Blender BVH/rays use float coordinates. Reject a far-off origin/scale on
    # which the nominal depth threshold cannot be meaningfully resolved.
    epsilon = max(2e-7, extent * 2e-7, max(map(abs, (*lo, *hi))) * 2e-7)
    margin = 8.0 * epsilon
    if extent < DEPTH_M or margin > DEPTH_M / 4:
        return FitScreen("unavailable", vertex_count=count, reason="source scale/origin exceeds screen precision")
    try:
        tree = BVHTree.FromPolygons(vertices, faces, all_triangles=True)
    except (ValueError, RuntimeError):
        return FitScreen("unavailable", vertex_count=count, reason="body BVH could not be built")
    deep = unknown = near = 0
    deepest = 0.0
    for coordinate in garment_vertices:
        p = Vector(coordinate)
        if any(p[i] < lo[i] or p[i] > hi[i] for i in range(3)):
            continue  # A vertex outside the closed body's AABB is not inside.
        _, _, _, distance = tree.find_nearest(p)
        if distance is None or not math.isfinite(distance):
            unknown += 1
            continue
        if distance <= DEPTH_M + margin:
            near += 1
            continue
        votes = []
        for direction in _RAY_DIRECTIONS:
            vote = _ray_vote(tree, p, direction, vertices, faces, 2.0 * extent, epsilon)
            if vote is not None:
                votes.append(vote)
                if votes[-1] != votes[0]:
                    break
            if len(votes) == 3:
                break
        if len(votes) != 3 or any(v != votes[0] for v in votes):
            unknown += 1
        elif votes[0]:
            deep += 1
            deepest = max(deepest, distance)
    return FitScreen(
        "deep_vertices" if deep else "inconclusive" if unknown else "no_deep_vertices",
        count, deep, unknown, near, deepest, margin,
    )


def inspect_selected(source, selected_as_supplied, flat_body, indices, lod0, local_from_canon, scale_abs):
    exclusion = selected_input_exclusion(source, selected_as_supplied=selected_as_supplied)
    if exclusion:
        return FitScreen("unavailable", reason=exclusion)
    if len(lod0["positions"]) > MAX_VERTICES:
        return FitScreen("unavailable", vertex_count=len(lod0["positions"]),
                         reason="generated LOD0 exceeds the vertex screen budget")
    # Replicate the exact candidate mesh transform before putting it in a Blender
    # datablock. Compare against the identical meter-space body input to the core.
    local = (local_from_canon @ Vector(p) for p in lod0["positions"])
    metric = [tuple(float(p[i]) * scale_abs[i] for i in range(3)) for p in local]
    return inspect(flat_body, indices, metric)
