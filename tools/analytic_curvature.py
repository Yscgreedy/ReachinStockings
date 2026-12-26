"""Bounded #110A experiment on explicit analytic offset surfaces, not a body fitter."""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import math
import time

Vec = tuple[float, float, float]
Face = tuple[int, int, int]
MAX_FACES = 16384
MAX_VERTICES = 16384
EPS = 1e-10  # metres; fixture scale is centimetres, see reference validation


@dataclass(frozen=True)
class Mesh:
    vertices: tuple[Vec, ...]
    faces: tuple[Face, ...]


class Rejected(ValueError):
    pass


def add(a: Vec, b: Vec) -> Vec:
    return tuple(x + y for x, y in zip(a, b))


def sub(a: Vec, b: Vec) -> Vec:
    return tuple(x - y for x, y in zip(a, b))


def scale(a: Vec, k: float) -> Vec:
    return tuple(x * k for x in a)


def dot(a: Vec, b: Vec) -> float:
    return sum(x * y for x, y in zip(a, b))


def cross(a: Vec, b: Vec) -> Vec:
    return (a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0])


def norm(a: Vec) -> float:
    return math.sqrt(dot(a, a))


def unit(a: Vec) -> Vec:
    r = norm(a)
    if not math.isfinite(r) or r <= EPS:
        raise Rejected("undefined normal/direction")
    return scale(a, 1/r)


def mix(a: Vec, b: Vec, c: Vec, i: float, j: float, k: float) -> Vec:
    return tuple(i*x + j*y + k*z for x, y, z in zip(a, b, c))


def edge(a: int, b: int) -> tuple[int, int]:
    return min(a, b), max(a, b)


@dataclass(frozen=True)
class Reference:
    kind: str
    radius: float
    gap: float
    minimum_gap: float
    maximum_gap: float
    height: float = 0.0

    def __post_init__(self):
        if (
            self.kind not in {"sphere", "cylinder"}
            or not all(math.isfinite(v) for v in (self.radius, self.gap, self.minimum_gap, self.maximum_gap, self.height))
            or not (0.01 <= self.radius <= 1.0)
            or not (0 < self.minimum_gap <= self.gap <= self.maximum_gap <= 0.25*self.radius)
            or (self.kind == "sphere" and self.height != 0)
            or (self.kind == "cylinder" and not 0.01 <= self.height <= 1.0)
        ):
            raise Rejected("unsupported analytic domain")

    @property
    def target(self) -> float:
        return self.radius + self.gap

    def radial(self, p: Vec) -> Vec:
        return p if self.kind == "sphere" else (p[0], p[1], 0.0)

    def closest_offset(self, p: Vec) -> Vec:
        radial = self.radial(p)
        return add(sub(p, radial), scale(unit(radial), self.target))


def topology(mesh: Mesh) -> dict[tuple[int, int], list[tuple[int, int, int]]]:
    vertices, faces = mesh.vertices, mesh.faces
    if not (0 < len(vertices) <= MAX_VERTICES and 0 < len(faces) <= MAX_FACES):
        raise Rejected("resource budget")
    if any(len(p) != 3 or any(not math.isfinite(x) or abs(x) > 2 for x in p) for p in vertices):
        raise Rejected("nonfinite/out-of-domain position")
    edges = {}
    incidents = [set() for _ in vertices]
    seen = set()
    for fi, f in enumerate(faces):
        if len(f) != 3 or len(set(f)) != 3 or any(type(i) is not int or not 0 <= i < len(vertices) for i in f):
            raise Rejected("invalid triangle")
        key = tuple(sorted(f))
        if key in seen:
            raise Rejected("duplicate triangle")
        seen.add(key)
        for i in f:
            incidents[i].add(fi)
        for a, b in zip(f, (f[1], f[2], f[0])):
            edges.setdefault(edge(a, b), []).append((fi, a, b))
    links = [dict() for _ in vertices]
    for (a, b), adjoining in edges.items():
        if len(adjoining) > 2:
            raise Rejected("nonmanifold edge")
        if len(adjoining) == 2:
            (i, x, y), (j, u, v) = adjoining
            if (x, y) != (v, u):
                raise Rejected("inconsistent winding")
            for k in (a, b):
                links[k].setdefault(i, set()).add(j)
                links[k].setdefault(j, set()).add(i)
    # A manifold edge count alone does not exclude a bow-tie vertex.
    for i, fan in enumerate(incidents):
        if not fan:
            raise Rejected("unreferenced vertex")
        reached = flood(next(iter(fan)), links[i])
        if reached != fan:
            raise Rejected("disconnected vertex fan")
    connected = {}
    for adjoining in edges.values():
        if len(adjoining) == 2:
            a, b = adjoining[0][0], adjoining[1][0]
            connected.setdefault(a, set()).add(b)
            connected.setdefault(b, set()).add(a)
    if len(flood(0, connected)) != len(faces):
        raise Rejected("unsupported disconnected surface")
    return edges


def flood(start: int, links: dict[int, set[int]]) -> set[int]:
    pending, seen = [start], {start}
    while pending:
        for n in links.get(pending.pop(), ()):
            if n not in seen:
                seen.add(n)
                pending.append(n)
    return seen


def boundary_loops(edges):
    next_vertex = {}
    previous = set()
    for adjoining in edges.values():
        if len(adjoining) == 1:
            _, a, b = adjoining[0]
            if a in next_vertex or b in previous:
                raise Rejected("nonmanifold boundary")
            next_vertex[a] = b
            previous.add(b)
    if next_vertex.keys() != previous:
        raise Rejected("open boundary chain")
    loops = []
    while next_vertex:
        start = min(next_vertex)
        loop, current = [], start
        while current in next_vertex:
            loop.append(current)
            current = next_vertex.pop(current)
        if current != start or len(loop) < 3:
            raise Rejected("invalid boundary cycle")
        loops.append(loop)
    return loops


def segment_radius_min(a: Vec, b: Vec) -> float:
    d = sub(b, a)
    d2 = dot(d, d)
    t = 0.0 if d2 == 0 else min(1.0, max(0.0, -dot(a, d)/d2))
    return norm(add(a, scale(d, t)))


def in_triangle(p: Vec, a: Vec, b: Vec, c: Vec, tol=1e-9) -> bool:
    u, v, w = sub(b, a), sub(c, a), sub(p, a)
    uu, uv, vv = dot(u, u), dot(u, v), dot(v, v)
    det = uu*vv - uv*uv
    if det <= 1e-24:
        return False
    s = (vv*dot(u, w) - uv*dot(v, w))/det
    t = (uu*dot(v, w) - uv*dot(u, w))/det
    return s >= -tol and t >= -tol and s+t <= 1+tol


def triangle_radius_range(a: Vec, b: Vec, c: Vec) -> tuple[float, float]:
    # Exact extrema (up to roundoff): convex norm attains max at a vertex;
    # its min is either an edge point or the origin's orthogonal projection.
    low = min(segment_radius_min(a, b), segment_radius_min(b, c), segment_radius_min(c, a))
    normal = cross(sub(b, a), sub(c, a))
    n2 = dot(normal, normal)
    if n2 > 1e-24:
        p = scale(normal, dot(a, normal)/n2)
        # A direct signed edge test avoids ill-conditioned barycentric
        # division on cylinder triangles that collapse in radial projection.
        # For uncertain near-boundary points, under-estimate min (fail closed).
        side = [dot(cross(sub(q, x), sub(p, x)), normal)
                for x, q in ((a, b), (b, c), (c, a))]
        if min(side) >= -1e-12*n2:
            low = min(low, norm(p))
    elif n2 > 0:
        # Refuse to certify a near-degenerate interior using an edge-only
        # minimum. The enclosing edge distance minus altitude is conservative.
        longest = max(norm(sub(b, a)), norm(sub(c, a)), norm(sub(c, b)))
        low = max(0.0, low - math.sqrt(n2)/longest)
    return low, max(norm(a), norm(b), norm(c))


def direction_angle(a: Vec, b: Vec) -> float:
    return math.degrees(math.acos(max(-1.0, min(1.0, dot(a, b)))))


def sphere_solid_angle(a: Vec, b: Vec, c: Vec) -> float:
    a, b, c = unit(a), unit(b), unit(c)
    return 2*math.atan2(dot(a, cross(b, c)), 1+dot(a, b)+dot(b, c)+dot(c, a))


def surface_certificate(mesh: Mesh, ref: Reference):
    edges = topology(mesh)
    loops = boundary_loops(edges)
    chi = len(mesh.vertices)-len(edges)+len(mesh.faces)
    if ref.kind == "sphere":
        if loops or chi != 2:
            raise Rejected("sphere requires one closed genus-zero component")
    else:
        if len(loops) != 2 or chi != 0:
            raise Rejected("cylinder requires one annulus")
        if any(not -EPS <= p[2] <= ref.height+EPS for p in mesh.vertices):
            raise Rejected("cylinder exceeds axial domain")
        heights = []
        for loop in loops:
            points = [mesh.vertices[i] for i in loop]
            heights.append(points[0][2])
            if any(abs(p[2]-points[0][2]) > EPS for p in points):
                raise Rejected("cylinder boundary is not axial ring")
            angles = [math.atan2(p[1], p[0]) for p in points]
            steps = [math.remainder(b-a, math.tau) for a, b in zip(angles, angles[1:]+angles[:1])]
            if (
                any(abs(x) <= 1e-12 or abs(x) >= math.pi-1e-12 for x in steps)
                or not (all(x > 0 for x in steps) or all(x < 0 for x in steps))
                or abs(abs(math.fsum(steps))-math.tau) > 1e-8
            ):
                raise Rejected("cylinder boundary does not cover one turn")
        if abs(min(heights)) > EPS or abs(max(heights)-ref.height) > EPS:
            raise Rejected("cylinder boundary does not span full height")

    radial_min, radial_max, angle_max = math.inf, 0.0, 0.0
    area_sum = squared_error = normal_squared_error = solid_angle = 0.0
    for f in mesh.faces:
        a, b, c = (mesh.vertices[i] for i in f)
        face_cross = cross(sub(b, a), sub(c, a))
        face_normal = unit(face_cross)
        area = 0.5*norm(face_cross)
        radial = [ref.radial(p) for p in (a,b,c)]
        gradients = [unit(p) for p in radial]
        # The radial projection Jacobian is positive throughout the face,
        # since the unnormalized radial direction is affine and the normal
        # is constant. This guards local folds as well as outward winding.
        if min(dot(face_normal, g) for g in gradients) <= 1e-9:
            raise Rejected("inward/degenerate/radially folded triangle")
        low, high = triangle_radius_range(*radial)
        radial_min, radial_max = min(radial_min, low), max(radial_max, high)
        angle_max = max(angle_max, *(direction_angle(face_normal, g) for g in gradients))
        if ref.kind == "sphere":
            solid_angle += sphere_solid_angle(*radial)
        area_sum += area
        for w in ((1/3,1/3,1/3), (.6,.2,.2), (.2,.6,.2), (.2,.2,.6)):
            p = mix(a,b,c,*w)
            r = ref.radial(p)
            squared_error += area*0.25*(norm(r)-ref.target)**2
            normal_squared_error += area*0.25*direction_angle(face_normal, unit(r))**2
    # Positive radial charts, single component and one sheet. For sphere,
    # total signed solid angle detects multiple covering; for annulus,
    # the two monotone boundary windings above fix the degree to one.
    if ref.kind == "sphere" and abs(solid_angle-4*math.pi) > 1e-8:
        raise Rejected("sphere does not cover one sheet")
    return {
        "vertices": len(mesh.vertices),
        "triangles": len(mesh.faces),
        "boundary_loops": len(loops),
        "clearance_min_m": radial_min-ref.radius,
        "clearance_max_m": radial_max-ref.radius,
        "forward_distance_bound_m": max(abs(radial_min-ref.target), abs(radial_max-ref.target)),
        "sample_area_weighted_rms_m": math.sqrt(squared_error/area_sum),
        "normal_angle_bound_deg": angle_max,
        "sample_normal_rms_deg": math.sqrt(normal_squared_error/area_sum),
    }


@dataclass(frozen=True)
class Refinement:
    linear: Mesh
    curved: Mesh
    fixed_vertices: frozenset[int]
    owners: tuple[int, ...]


def refine(mesh: Mesh, ref: Reference, level: int, protected_faces=frozenset()) -> Refinement:
    if type(level) is not int or not 1 <= level <= 3:
        raise Rejected("unsupported level")
    n = 2**level
    if len(mesh.faces)*n*n > MAX_FACES:
        raise Rejected("triangle budget")
    if any(type(i) is not int or not 0 <= i < len(mesh.faces) for i in protected_faces):
        raise Rejected("invalid protected face")
    edges = topology(mesh)
    surface_certificate(mesh, ref)
    if any(abs(norm(ref.radial(p))-ref.target) > EPS for p in mesh.vertices):
        raise Rejected("source is not on the explicit offset reference")
    frozen_edges = {
        e for e, adjacent in edges.items()
        if len(adjacent) == 1 or any(fi in protected_faces for fi, _, _ in adjacent)
    }
    points = list(mesh.vertices)
    fixed = set(range(len(points)))
    keys = {}
    triangles, owners = [], []
    for fi, ids in enumerate(mesh.faces):
        a,b,c = (mesh.vertices[i] for i in ids)

        def vertex(i, j):
            weights = (n-i-j,i,j)
            nonzero = [k for k, w in enumerate(weights) if w]
            if len(nonzero) == 1:
                return ids[nonzero[0]]
            if len(nonzero) == 2:
                m, k = sorted(nonzero, key=lambda q: ids[q])
                e = (ids[m],ids[k])
                key = ("edge", *e, weights[k])
                p = add(mesh.vertices[e[0]], scale(sub(mesh.vertices[e[1]],mesh.vertices[e[0]]),weights[k]/n))
                freeze = e in frozen_edges
            else:
                key = ("face",fi,i,j)
                p = mix(a,b,c,*(w/n for w in weights))
                freeze = fi in protected_faces
            if key not in keys:
                if len(points) >= MAX_VERTICES:
                    raise Rejected("vertex budget")
                keys[key] = len(points)
                points.append(p)
            idx = keys[key]
            if freeze:
                fixed.add(idx)
            return idx

        for i in range(n):
            for j in range(n-i):
                triangles.append((vertex(i,j),vertex(i+1,j),vertex(i,j+1)))
                owners.append(fi)
                if i+j+2 <= n:
                    triangles.append((vertex(i+1,j),vertex(i+1,j+1),vertex(i,j+1)))
                    owners.append(fi)
    linear = Mesh(tuple(points),tuple(triangles))
    curved = Mesh(tuple(p if i in fixed else ref.closest_offset(p) for i,p in enumerate(points)),linear.faces)
    certificate = surface_certificate(curved,ref)
    # Validate the entire piecewise planar output, not just its vertices.
    if (
        certificate["clearance_min_m"] < ref.minimum_gap-EPS
        or certificate["clearance_max_m"] > ref.maximum_gap+EPS
        or certificate["clearance_max_m"] > ref.target-ref.radius+EPS
    ):
        raise Rejected("candidate triangle interior violates clearance/offset envelope")
    for f, source in zip(curved.faces, owners):
        p,q,r = (curved.vertices[i] for i in f)
        a,b,c = (mesh.vertices[i] for i in mesh.faces[source])
        if dot(unit(cross(sub(q,p),sub(r,p))),unit(cross(sub(b,a),sub(c,a)))) <= 1e-9:
            raise Rejected("candidate flips relative to source triangle")
    return Refinement(linear,curved,frozenset(fixed),tuple(owners))


def fixture(ref: Reference) -> Mesh:
    r = ref.target
    n = 16
    if ref.kind == "cylinder":
        vertices = tuple((r*math.cos(math.tau*i/n),r*math.sin(math.tau*i/n),ref.height*j/2)
                         for j in range(3) for i in range(n))
        faces = []
        for j in range(2):
            for i in range(n):
                a,b = j*n+i,j*n+(i+1)%n
                faces.extend(((a,b,b+n),(a,b+n,a+n)))
        return Mesh(vertices,tuple(faces))
    latitude = 6
    vertices = [(0.,0.,r)]
    for j in range(1,latitude):
        theta = math.pi*j/latitude
        vertices.extend((r*math.sin(theta)*math.cos(math.tau*i/n),r*math.sin(theta)*math.sin(math.tau*i/n),r*math.cos(theta))
                        for i in range(n))
    bottom = len(vertices)
    vertices.append((0.,0.,-r))
    faces = [(0,1+i,1+(i+1)%n) for i in range(n)]
    for j in range(latitude-2):
        for i in range(n):
            a,b = 1+j*n+i,1+j*n+(i+1)%n
            faces.extend(((a,a+n,b+n),(a,b+n,b)))
    faces.extend((1+(latitude-2)*n+i,bottom,1+(latitude-2)*n+(i+1)%n) for i in range(n))
    return Mesh(tuple(vertices),tuple(faces))


def reverse_radial_samples(mesh: Mesh, ref: Reference, bound: float) -> dict:
    # Registered radial distance is an upper bound on reverse nearest
    # surface distance, not an exact closest-triangle measurement.
    triangles = []
    for f in mesh.faces:
        a,b,c = (mesh.vertices[i] for i in f)
        triangles.append((a,b,c,unit(cross(sub(b,a),sub(c,a)))))
    errors = []
    for j in range(6):
        for i in range(12):
            phi = math.tau*(i+0.371)/12
            f = (j+0.413)/6
            if ref.kind == "sphere":
                z = 2*f-1
                d = (math.sqrt(1-z*z)*math.cos(phi),math.sqrt(1-z*z)*math.sin(phi),z)
                origin = (0.,0.,0.)
            else:
                d = (math.cos(phi),math.sin(phi),0.)
                origin = (0.,0.,f*ref.height)
            hits = []
            for a,b,c,n in triangles:
                den = dot(n,d)
                if den <= 1e-12:
                    continue
                t = dot(n,sub(a,origin))/den
                if t > 0 and in_triangle(add(origin,scale(d,t)),a,b,c):
                    if not any(abs(t-h) <= EPS for h in hits):
                        hits.append(t)
            if len(hits) != 1:
                raise Rejected("reverse radial sample missing or multiply covered")
            errors.append(abs(hits[0]-ref.target))
    if max(errors) > bound+EPS:
        raise Rejected("reverse sample exceeds forward certificate")
    return {"reverse_registered_samples":len(errors),"reverse_registered_max_m":max(errors),
            "reverse_registered_rms_m":math.sqrt(sum(e*e for e in errors)/len(errors))}


def experiment(kind: str) -> dict:
    ref = Reference(kind,0.05,0.003,0.001,0.003,0.12 if kind=="cylinder" else 0.)
    base = fixture(ref)
    start = time.perf_counter()
    trial = refine(base,ref,2)
    cost = time.perf_counter()-start
    results = {}
    for label, mesh in (("original",base),("linear",trial.linear),("curved",trial.curved)):
        metrics = surface_certificate(mesh,ref)
        metrics.update(reverse_radial_samples(mesh,ref,metrics["forward_distance_bound_m"]))
        results[label] = metrics
    if trial.linear.faces != trial.curved.faces or any(trial.linear.vertices[i] != trial.curved.vertices[i] for i in trial.fixed_vertices):
        raise Rejected("same topology/fixed vertex invariant")
    return {"reference":ref.__dict__,"level":2,"protected_or_boundary_vertices":len(trial.fixed_vertices),
            "reconstruction_and_certificate_wall_s":cost,"metrics":results}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--surface",choices=("sphere","cylinder","both"),default="both")
    args = parser.parse_args()
    kinds = ("sphere","cylinder") if args.surface=="both" else (args.surface,)
    print(json.dumps({k:experiment(k) for k in kinds},indent=2,allow_nan=False))


if __name__ == "__main__":
    main()
