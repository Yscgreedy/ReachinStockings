#!/usr/bin/env python3
"""#119A: closed-toe *front-chart* contact/bridge experiment; no real mesh fit."""

from dataclasses import dataclass, replace
import json
import math
import time


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return (y*w-z*v, z*u-x*w, x*v-y*u)


@dataclass(frozen=True)
class FootFrame:
    # Same coordinate semantics as #117 LocalFootFrame. Caller supplies labels.
    ankle_band_center_m: tuple = (0., 0., 0.)
    lateral: tuple = (1., 0., 0.)
    up: tuple = (0., 1., 0.)
    forward: tuple = (0., 0., 1.)

    def handedness(self):
        basis = (self.lateral, self.up, self.forward)
        if any(len(v) != 3 or not all(math.isfinite(k) for k in v)
               for v in (*basis, self.ankle_band_center_m)):
            raise ValueError("invalid reference axes")
        for i, a in enumerate(basis):
            for j, b in enumerate(basis):
                if abs(dot(a, b) - (i == j)) > 1e-9:
                    raise ValueError("non-orthonormal reference axes")
        return dot(cross(self.lateral, self.up), self.forward)

    def world(self, x, y, s):
        return tuple(o+x*a+y*b+s*c for o, a, b, c in
                     zip(self.ankle_band_center_m, self.lateral, self.up, self.forward))


@dataclass(frozen=True)
class Observation:
    # Narrow analogue of #117 observation gate, not an external mesh loader.
    # These are fixture annotations, never inferred anatomical landmarks.
    frame: FootFrame = FootFrame()
    confidence: float = 0.8
    fallback: str | None = None
    transition_m: tuple | None = (.106, .112)
    peak_count: int = 2
    closed_toe: bool = True

    def supported(self):
        return (self.closed_toe is True and self.fallback is None and math.isfinite(self.confidence)
                and 0 < self.confidence <= 1 and self.peak_count >= 2
                and self.transition_m is not None
                and len(self.transition_m) == 2
                and all(math.isfinite(v) for v in self.transition_m)
                and self.transition_m[0] < self.transition_m[1])


# All distances are metres in an explicitly authored analytic reference chart.
# Nothing here asserts anatomical identity, textile thickness, force, or tension.
CLEARANCE = .0006
CONTACT_TARGET = .00115
BRIDGE_SAG = .0020
BASELINE_MARGIN = .0045
CONTACT_MAX = .0028
NEAR = .0020  # engineering diagnostic readout; not a physical fit tolerance
MEMBRANE_PROXY = .16
BEND_PROXY = .08
PROJECTED_TOL = 1e-9
VALIDATION_EPS = 1e-10
MAX_ITERS = 1200
XS = tuple(i*.003 for i in range(-15, 16))
YS = tuple(j*.0025 for j in range(-8, 9))
PEAK_A = (-.018, .164)
PEAK_B = (.021, .154)
# Two asymmetric peaks and a deliberate trough. PL reference definition:
# analytic profile at nodes, fixed triangles interpolate them, not a sampled
# assertion about surfaces between nodes outside this exact chart model.
PROFILE = ((-.045, .131), (-.030, .149), (-.021, .163), PEAK_A,
           (-.015, .163), (-.012, .156), (0., .136), (.015, .147),
           (.018, .153), PEAK_B, (.024, .153), (.036, .143), (.045, .131))


def lerp(a, b, t):
    return a+(b-a)*t


def profile_at(x):
    for (x0,s0), (x1,s1) in zip(PROFILE, PROFILE[1:]):
        if x <= x1 + 1e-12:
            return lerp(s0, s1, (x-x0)/(x1-x0))
    raise ValueError("outside authored profile")


def chord_at(x):
    x0,s0 = PEAK_A
    x1,s1 = PEAK_B
    return lerp(s0, s1, (x-x0)/(x1-x0))


@dataclass(frozen=True)
class Chart:
    frame: FootFrame
    observation: Observation
    xy: tuple
    uv: tuple
    triangles: tuple
    body: tuple
    baseline: tuple
    lower: tuple
    upper: tuple
    bridge_floor: tuple
    target: tuple
    weights: tuple
    regions: tuple
    fixed: tuple
    edges: tuple
    triples: tuple


def fixture(observation=Observation()):
    frame = observation.frame
    handedness = frame.handedness()
    nx, ny = len(XS), len(YS)
    xy, uv, body, baseline, lower, upper_bounds, floor, target, weights, regions, fixed = (
        [] for _ in range(11))
    for j, y in enumerate(YS):
        # Vertical curvature of front section; same value for both peaks.
        roll = -.017*(y/.020)**2
        for i, x in enumerate(XS):
            xy.append((x,y))
            uv.append((i/(nx-1),j/(ny-1)))
            b = profile_at(x)+roll
            chord = (chord_at(x)+roll if PEAK_A[0] <= x <= PEAK_B[0] else b)
            upper = max(b, chord)+BASELINE_MARGIN
            is_boundary = i in (0,nx-1) or j in (0,ny-1)
            # Authored contact cores are only the near-peak shoulder, not the
            # lower sides of a valley. A shoulder is not an anatomical toe.
            is_contact = (min(abs(x-PEAK_A[0]), abs(x-PEAK_B[0])) <= .0031
                          and abs(y)<=.0125+1e-12)
            is_span = PEAK_A[0]+.0031 < x < PEAK_B[0]-.0031
            between_peaks = PEAK_A[0] <= x <= PEAK_B[0]
            bridge = chord+CONTACT_TARGET-BRIDGE_SAG if between_peaks else -math.inf
            bmin = max(b+CLEARANCE, bridge)
            # Fixed boundary takes precedence: exact original upper value.
            region = ("fixed_rim" if is_boundary else "bridge" if is_span
                      else "contact" if is_contact else "side")
            goal = b+(CONTACT_TARGET if region == "contact" else .00155)
            hi = min(upper,b+CONTACT_MAX) if region=="contact" else upper
            body.append(b)
            baseline.append(upper)
            lower.append(upper if is_boundary else bmin)
            upper_bounds.append(hi)
            floor.append(bridge)
            target.append(min(hi,max(bmin,goal)))
            weights.append(1.5 if region == "contact" else 1.)
            regions.append(region)
            fixed.append(is_boundary)
    assert all(l <= h for l,h in zip(lower,upper_bounds))
    tris, edges, triples = [], [], []
    for j in range(ny):
        for i in range(nx):
            k = j*nx+i
            if i<nx-1:
                edges.append((k,k+1))
            if j<ny-1:
                edges.append((k,k+nx))
            if 0<i<nx-1:
                triples.append((k-1,k,k+1))
            if 0<j<ny-1:
                triples.append((k-nx,k,k+nx))
            if i<nx-1 and j<ny-1:
                a,b,c,d = k,k+1,k+nx,k+nx+1
                # Face normals point toward local +forward on either side.
                pair = [(a,b,d),(a,d,c)]
                tris.extend(pair if handedness>0 else [(a,c,b) for a,b,c in pair])
    return Chart(frame,observation,tuple(xy),tuple(uv),tuple(tris),tuple(body),
                 tuple(baseline),tuple(lower),tuple(upper_bounds),tuple(floor),tuple(target),
                 tuple(weights),tuple(regions),tuple(fixed),tuple(edges),tuple(triples))


def energy_gradient(chart, z):
    """Convex height-field objective; no material/tension calibration."""
    e = 0.
    g = [0.]*len(z)
    for i, (zi, t, w) in enumerate(zip(z, chart.target, chart.weights)):
        d = zi-t
        e += .5*w*d*d
        g[i] += w*d
    # Membrane proxy regularizes change of first differences from baseline.
    # It is not a physical 3D rest-length/strain energy.
    for a,b in chart.edges:
        d = (z[b]-z[a])-(chart.baseline[b]-chart.baseline[a])
        e += .5*MEMBRANE_PROXY*d*d
        g[b] += MEMBRANE_PROXY*d
        g[a] -= MEMBRANE_PROXY*d
    # Curvature proxy: penalize local second differences over the fixed grid.
    for a,b,c in chart.triples:
        d = z[a]-2*z[b]+z[c]
        e += .5*BEND_PROXY*d*d
        g[a] += BEND_PROXY*d
        g[b] -= 2*BEND_PROXY*d
        g[c] += BEND_PROXY*d
    return e,g


def project(chart, z, g, step):
    return [min(hi, max(lo, v-step*d))
            for v,d,lo,hi in zip(z,g,chart.lower,chart.upper)]


def solve(chart, max_iters=MAX_ITERS):
    if (not chart.observation.supported()
            or chart.observation.frame != chart.frame):
        return chart.baseline,{"status":"fallback_unreliable_observation",
                               "iterations":0,"projected_residual_m":None}
    if not 1 <= max_iters <= MAX_ITERS:
        raise ValueError("iteration budget out of range")
    z = list(chart.baseline)
    # Gershgorin/row-sum bound for 2D graph, 4 edges/node & 1D second
    # difference stencils in both axes: 8*membrane + 32*curvature.
    step = .9/(max(chart.weights)+8*MEMBRANE_PROXY+32*BEND_PROXY)
    e0,_ = energy_gradient(chart,z)
    for it in range(1,max_iters+1):
        e,g = energy_gradient(chart,z)
        p = project(chart,z,g,step)
        residual = max(abs(a-b)/step for a,b in zip(z,p))
        if residual <= PROJECTED_TOL:
            candidate = tuple(z)
            gates = certify(chart,candidate)
            result = {"status":"candidate" if gates["accepted"] else "fallback_certificate",
                      "iterations":it,"projected_residual_m":residual,
                      "energy_initial_m2":e0,"energy_final_m2":e}
            return candidate if gates["accepted"] else chart.baseline, result
        z = p
    return chart.baseline,{"status":"fallback_iteration_budget","iterations":max_iters,
                           "projected_residual_m":residual,
                           "energy_initial_m2":e0,"energy_last_m2":e}


def world_mesh(chart,z):
    return tuple(chart.frame.world(x,y,s) for (x,y),s in zip(chart.xy,z))


def certify(chart,z,*,uv=None,triangles=None):
    """Numerical certificate scoped to this fixed, single-valued PL chart.

    Registered +forward clearance is a piecewise-linear difference over the
    exact matching XY triangulation, so vertex extrema bound whole triangles.
    Not normal/Euclidean clearance, whole-body enclosure or a self-intersection
    certificate on a general 3D mesh.
    """
    uv = chart.uv if uv is None else uv
    triangles = chart.triangles if triangles is None else triangles
    if len(z)!=len(chart.xy) or not all(math.isfinite(v) for v in z):
        return {"accepted":False,"failures":["invalid_heights"]}
    failures = []
    contiguous_chart = uv==chart.uv and triangles==chart.triangles
    if not contiguous_chart:
        failures.append("chart_topology_or_uv_changed")
    gaps = [s-b for s,b in zip(z,chart.body)]
    min_gap = min(gaps)
    contact_max = max(g for g,r in zip(gaps,chart.regions) if r=="contact")
    min_bridge = min(s-f for s,f in zip(z,chart.bridge_floor) if math.isfinite(f))
    max_outside = max(s-b for s,b in zip(z,chart.baseline))
    boundary_error = max(abs(s-b) for s,b,f in zip(z,chart.baseline,chart.fixed) if f)
    if min_gap < CLEARANCE-VALIDATION_EPS:
        failures.append("body_clearance")
    if min_bridge < -VALIDATION_EPS:
        failures.append("bridge_collapse")
    if contact_max > CONTACT_MAX+VALIDATION_EPS:
        failures.append("contact_too_far")
    if max_outside>VALIDATION_EPS:
        failures.append("inflation")
    if boundary_error>0:
        failures.append("fixed_boundary_moved")
    bends = [abs(z[a]-2*z[b]+z[c]) for a,b,c in chart.triples]
    max_bend = max(bends)
    bend_rms = math.sqrt(sum(v*v for v in bends)/len(bends))
    # Fixed-chart finite differences are a geometric surrogate, not curvature
    # in 1/m. Reject a greater worst stencil than the baseline at equal grid.
    bend_limit = max(abs(chart.baseline[a]-2*chart.baseline[b]+chart.baseline[c])
                     for a,b,c in chart.triples)
    if max_bend>bend_limit+VALIDATION_EPS:
        failures.append("second_difference_budget")
    min_projected_area, min_uv_area = math.inf, math.inf
    if contiguous_chart:
        verts = world_mesh(chart,z)
        handedness = chart.frame.handedness()
        for a,b,c in triangles:
            normal = cross(sub(verts[b],verts[a]),sub(verts[c],verts[a]))
            min_projected_area = min(min_projected_area,.5*dot(normal,chart.frame.forward))
            u,v = sub(uv[b],uv[a]),sub(uv[c],uv[a])
            min_uv_area = min(min_uv_area,.5*handedness*(u[0]*v[1]-u[1]*v[0]))
        if min_projected_area<=1e-12 or min_uv_area<=1e-12:
            failures.append("fold_or_zero_area")
    else:
        min_projected_area = min_uv_area = None
    return {"accepted":not failures,"failures":failures,
            "min_forward_clearance_m":min_gap,"max_contact_forward_gap_m":contact_max,
            "min_bridge_floor_margin_m":min_bridge,"max_inflation_m":max_outside,
            "fixed_boundary_error_m":boundary_error,
            "max_abs_second_difference_m":max_bend,
            "rms_second_difference_m":bend_rms,"second_difference_budget_m":bend_limit,
            "min_projected_face_area_m2":min_projected_area,"min_oriented_uv_area":min_uv_area}


def percentile(sample,p):
    # Deterministic area-weighted quantile, one centroid per eligible triangle.
    ordered = sorted(sample)
    total = sum(w for _,w in ordered)
    accum = 0.
    for v,w in ordered:
        accum += w
        if accum>=p*total:
            return v
    return ordered[-1][0]


def summaries(chart,z):
    verts = world_mesh(chart,z)
    values = {r:[] for r in ("contact","bridge","side","fixed_rim")}
    # Tag only faces whose vertices share the authored region; omit mixed.
    for a,b,c in chart.triangles:
        r = chart.regions[a]
        if chart.regions[b]!=r or chart.regions[c]!=r:
            continue
        n = cross(sub(verts[b],verts[a]),sub(verts[c],verts[a]))
        area = .5*math.sqrt(dot(n,n))
        gap = sum(z[i]-chart.body[i] for i in (a,b,c))/3
        values[r].append((gap,area))
    out = {}
    for name,samples in values.items():
        if not samples:
            out[name] = None
            continue
        area = sum(w for _,w in samples)
        out[name] = {"faces":len(samples),"area_m2":area,
                     "p50_forward_gap_m":percentile(samples,.5),
                     "p95_forward_gap_m":percentile(samples,.95),
                     "near_fraction_at_2mm":sum(w for g,w in samples if g<=NEAR)/area}
    return out


def negative_cases(chart,z):
    contact = next(i for i,r in enumerate(chart.regions) if r=="contact")
    inflated = tuple(s if f else s+.006 for s,f in zip(z,chart.fixed))
    penetrated = list(z)
    penetrated[contact] = chart.body[contact]-.0002
    collapsed = tuple(b+CLEARANCE if r=="bridge" else s
                      for b,s,r in zip(chart.body,z,chart.regions))
    # A one-node side bump never exceeds the initial safe envelope, but
    # violates its fixed-grid second-difference budget.
    kink = list(z)
    i = chart.xy.index((XS[3], YS[1]))
    kink[i] = chart.baseline[i]
    return {"inflated":certify(chart,inflated),
            "penetrated":certify(chart,penetrated),
            "collapsed_nonpenetrating":certify(chart,collapsed),
            "bounded_but_kinked":certify(chart,kink)}


def peak_section(chart, z):
    y = 0.
    a = min(range(len(chart.xy)), key=lambda i: abs(chart.xy[i][0]-PEAK_A[0])+abs(chart.xy[i][1]-y))
    b = min(range(len(chart.xy)), key=lambda i: abs(chart.xy[i][0]-PEAK_B[0])+abs(chart.xy[i][1]-y))
    trough = chart.xy.index((0., y))
    return {"longitudinal_peak_difference_m":z[a]-z[b],
            "gap_at_a_m":z[a]-chart.body[a],
            "gap_at_b_m":z[b]-chart.body[b],
            "registered_gap_at_trough_m":z[trough]-chart.body[trough],
            "fixed_rim_vertices":sum(chart.fixed)}


def report(observation=Observation()):
    chart = fixture(observation)
    start = time.perf_counter()
    z,solution = solve(chart)
    section = [{"lateral_m":x,"body_forward_m":chart.body[i],
                "baseline_forward_m":chart.baseline[i],"candidate_forward_m":z[i],
                "bridge_floor_forward_m":chart.bridge_floor[i] if math.isfinite(chart.bridge_floor[i]) else None,
                "region":chart.regions[i]}
               for i,(x,y) in enumerate(chart.xy) if y==0.]
    return {"scope":"authored asymmetric two-peak PL front chart, not production, not CC0 fit",
            "provenance":"known fixture slopes, authored masks and #117-style frame gate",
            "vertices":len(z),"triangles":len(chart.triangles),
            "solver":{**solution,"seconds":time.perf_counter()-start},
            "coefficients":{"reference_slope_proxy":MEMBRANE_PROXY,"second_diff_proxy":BEND_PROXY},
            "baseline":{"certificate":certify(chart,chart.baseline),
                        "summaries":summaries(chart,chart.baseline),
                        "section":peak_section(chart,chart.baseline)},
            "candidate":{"certificate":certify(chart,z),"summaries":summaries(chart,z),
                         "section":peak_section(chart,z)},
            "midsection":section,"negatives":negative_cases(chart,z)}


if __name__=="__main__":
    print(json.dumps(report(),indent=2,allow_nan=False))
