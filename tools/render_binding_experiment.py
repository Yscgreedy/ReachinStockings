"""#114A staged render binding experiment on an authored two-face physical strip."""
from dataclasses import dataclass
import hashlib
import json
import math
import time
import tracemalloc

REST = ((-.10, 0., 0.), (0., 0., 0.), (0., .12, 0.), (.10, 0., 0.))
SOURCE = ((0, 1, 2), (1, 3, 2))
DT = 1 / 60
TOL = 1e-12
LEVELS = (1, 2, 4)
# The two charts share physical IDs 1,2 but deliberately separate their UVs.
SEAM_IDS = frozenset({1, 2})


class Rejected(ValueError):
    pass


def add(a, b):
    return tuple(x + y for x, y in zip(a, b))


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def mul(a, k):
    return tuple(x * k for x in a)


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return y*w-z*v, z*u-x*w, x*v-y*u


def dot(a, b):
    return sum(x*y for x, y in zip(a, b))


def norm(a):
    return math.sqrt(dot(a, a))


def unit(a):
    length = norm(a)
    if not math.isfinite(length) or length < 1e-10:
        raise Rejected("degenerate physical or render frame")
    return mul(a, 1/length)


def mix(values, weights):
    return tuple(sum(w*p[i] for p, w in zip(values, weights)) for i in range(len(values[0])))


@dataclass(frozen=True)
class Pose:
    positions: tuple
    triangles: tuple
    time_s: float
    # Authored, nominal scalar channels, NOT physical strain/contact pressure.
    stretch: tuple
    contact: tuple


@dataclass(frozen=True)
class Binding:
    source_triangle: int
    numerators: tuple
    tangent_coefficients: tuple
    normal_offset_m: float


@dataclass(frozen=True)
class Plan:
    denominator: int
    source: tuple
    bindings: tuple
    triangles: tuple
    uv: tuple


@dataclass(frozen=True)
class Render:
    positions: tuple
    coarse_normals: tuple
    face_normals: tuple
    stretch: tuple
    contact: tuple
    seam_error_m: float


def fixture_grid(n):
    """Only a two-face fixture, mirroring #111 dyadic per-corner reference records."""
    if type(n) is not int or n not in LEVELS:
        raise Rejected("unsupported fixture subdivision")
    coordinates = [(n-i-j, i, j) for i in range(n+1) for j in range(n+1-i)]
    ids = {w: i for i, w in enumerate(coordinates)}

    def index(i, j):
        return ids[(n-i-j, i, j)]

    faces = []
    for i in range(n):
        for j in range(n-i):
            faces.append((index(i,j),index(i+1,j),index(i,j+1)))
            if i+j+2 <= n:
                faces.append((index(i+1,j),index(i+1,j+1),index(i,j+1)))
    return coordinates, faces


def bind(n, detail=True):
    bary, child_faces = fixture_grid(n)
    bindings, faces, uv = [], [], []
    for owner in range(len(SOURCE)):
        first = len(bindings)
        for num in bary:
            a, b, c = (x/n for x in num)
            shape = 27*a*b*c if detail else 0.
            # A nominal smooth local-height detail, zero on all source edges.
            # Tangential coefficients are dimensionless in the two source
            # edges; normal offset is metres and transported without scaling.
            bindings.append(Binding(owner,num,(.010*shape,-.008*shape),.001*shape))
            uv.append((.4*b if owner == 0 else 1-.4*b,c))
        faces.extend(tuple(first+i for i in f) for f in child_faces)
    return Plan(n,SOURCE,tuple(bindings),tuple(faces),tuple(uv))


def physical_key(binding):
    ids = SOURCE[binding.source_triangle]
    return tuple(sorted((i,w) for i,w in zip(ids,binding.numerators) if w))


def frame_geometry(pose):
    if (pose.triangles != SOURCE or len(pose.positions) != len(REST)
            or any(len(p)!=3 or not all(math.isfinite(v) for v in p) for p in pose.positions)
            or not math.isfinite(pose.time_s)
            or any(len(s)!=len(REST) or not all(math.isfinite(v) for v in s)
                   for s in (pose.stretch,pose.contact))):
        raise Rejected("physical topology or state changed")
    frames = []
    for f in SOURCE:
        a,b,c = (pose.positions[i] for i in f)
        u,v = sub(b,a),sub(c,a)
        frames.append((a,u,v,unit(cross(u,v))))
    return frames


def transfer(plan, pose):
    """One-way, fail-closed mapping of fixed coarse state; never advances physics."""
    coordinates, child_faces = fixture_grid(plan.denominator)
    expected = tuple(tuple(i+len(coordinates)*f for i in tri)
                     for f in range(len(SOURCE)) for tri in child_faces)
    if (plan.source != SOURCE or len(plan.bindings)!=len(SOURCE)*len(coordinates)
            or len(plan.uv)!=len(plan.bindings) or plan.triangles!=expected):
        raise Rejected("missing reference or changed render connectivity")
    frames = frame_geometry(pose)
    positions, normals, stretch, contact = [], [], [], []
    seam = {}
    for j, binding in enumerate(plan.bindings):
        face = binding.source_triangle
        num = binding.numerators
        if (type(face) is not int or face != j//len(coordinates)
                or len(num)!=3 or any(type(x) is not int or x<0 for x in num)
                or sum(num)!=plan.denominator or num!=coordinates[j%len(coordinates)]
                or len(binding.tangent_coefficients)!=2
                or any(not math.isfinite(x) or abs(x)>.05 for x in binding.tangent_coefficients)
                or not math.isfinite(binding.normal_offset_m) or not 0.<=binding.normal_offset_m<=.001):
            raise Rejected("invalid source face, barycentric reference or local offset")
        w = tuple(x/plan.denominator for x in num)
        expected_uv = (.4*w[1] if face == 0 else 1-.4*w[1],w[2])
        if plan.uv[j]!=expected_uv:
            raise Rejected("render UV reference changed")
        a,u,v,n = frames[face]
        tx,ty = binding.tangent_coefficients
        if min(w[1]+tx,w[2]+ty,1.-w[1]-tx-w[2]-ty)<-TOL:
            raise Rejected("local offset exits source triangle")
        p = add(add(add(a,mul(u,w[1]+tx)),mul(v,w[2]+ty)),mul(n,binding.normal_offset_m))
        positions.append(p)
        normals.append(n)
        stretch.append(sum(x*pose.stretch[i] for x,i in zip(w,SOURCE[face])))
        contact.append(sum(x*pose.contact[i] for x,i in zip(w,SOURCE[face])))
        key=physical_key(binding)
        if set(i for i,_ in key)<=SEAM_IDS:
            seam.setdefault(key,[]).append(j)
    if len(seam)!=plan.denominator+1 or any(len(v)!=2 for v in seam.values()):
        raise Rejected("missing duplicated seam reference")
    seam_error = 0.
    for a,b in seam.values():
        if plan.uv[a]==plan.uv[b]:
            raise Rejected("separate UV charts were welded")
        seam_error=max(seam_error,norm(sub(positions[a],positions[b])))
    if seam_error>TOL:
        raise Rejected("incompatible seam transport")

    face_normals = []
    for a,b,c in plan.triangles:
        n = unit(cross(sub(positions[b],positions[a]),sub(positions[c],positions[a])))
        if dot(n,normals[a])<=1e-9:
            raise Rejected("render triangle folded")
        face_normals.append(n)
    return Render(tuple(positions),tuple(normals),tuple(face_normals),tuple(stretch),tuple(contact),seam_error)


def rotate(p):
    # Known rigid transform (about X followed by about Z), independent oracle.
    c,s = math.cos(.43),math.sin(.43)
    x,y,z = p
    y,z = c*y-s*z,s*y+c*z
    c,s = math.cos(-.71),math.sin(-.71)
    return c*x-s*y,s*x+c*y,z


def poses():
    states=[]
    for i in range(9):
        t=i/8
        a=(.002*t, -.003*t, .004*t)
        u=(.008*t, .12*(1+.05*t), .004*t)
        # Hinge plus different axial stretches/shears on each side.
        left=(-.10*(1-.10*t),-.008*t,.004*t)
        right=(.10*(1+.20*t)*math.cos(.9*t),.012*t,-.10*(1+.20*t)*math.sin(.9*t))
        p=(add(a,left),a,add(a,u),add(a,right))
        states.append(Pose(p,SOURCE,i*DT,(1.,1.1+.04*t,1.2,1.05+.12*t),
                           (.1+.2*t,.2,.8-.1*t,.3)))
    return tuple(states)


def rigid_pose(rest):
    return Pose(tuple(add(rotate(p),(.3,-.4,.2)) for p in rest.positions),
                rest.triangles,rest.time_s,rest.stretch,rest.contact)


def digest(states):
    return hashlib.sha256(repr(states).encode()).hexdigest()


def affine_error(plan, pose, output):
    errors=[]
    for binding,p in zip(plan.bindings,output.positions):
        w=tuple(x/plan.denominator for x in binding.numerators)
        expected=mix(tuple(pose.positions[i] for i in SOURCE[binding.source_triangle]),w)
        errors.append(norm(sub(p,expected)))
    return max(errors)


def normal_error(plan, render):
    return max(math.degrees(math.acos(max(-1.,min(1.,dot(render.coarse_normals[f[0]],n)))))
               for f,n in zip(plan.triangles,render.face_normals))


def lbs_counterexample():
    # Two endpoint weights select different bones. Bone 0 identity, bone 1
    # rotates +90 degrees around Z. Interpolating weights and skinning the
    # midpoint is not barycentric tracking of the already-skinned endpoints.
    a,b=(0.,0.,0.),(.10,0.,0.)
    midpoint=mul(add(a,b),.5)
    def bone1(p):
        return -p[1],p[0],p[2]
    tracked=mul(add(a,bone1(b)),.5)
    independently_skinned=mul(add(midpoint,bone1(midpoint)),.5)
    return {"barycentric_m":tracked,"interpolated_skin_m":independently_skinned,
            "discrepancy_m":norm(sub(tracked,independently_skinned))}


def run():
    states=poses()
    rest=states[0]
    start_hash=digest(states)
    metrics={}
    previous=None
    for n in LEVELS:
        tracemalloc.start()
        started=time.perf_counter()
        plan=bind(n)
        binding_s=time.perf_counter()-started
        started=time.perf_counter()
        outputs=tuple(transfer(plan,p) for p in states)
        transfer_s=(time.perf_counter()-started)/len(states)
        _,peak_bytes=tracemalloc.get_traced_memory()
        tracemalloc.stop()

        affine=bind(n,False)
        rigid=transfer(plan,rigid_pose(rest))
        rigid_error=max(norm(sub(b,add(rotate(a),(.3,-.4,.2))))
                        for a,b in zip(outputs[0].positions,rigid.positions))
        affine_outputs=tuple(transfer(affine,p) for p in states)
        offset=max(norm(sub(a,b)) for detailed,linear in zip(outputs,affine_outputs)
                   for a,b in zip(detailed.positions,linear.positions))
        normal_components=[dot(sub(a,b),normal)
                           for detailed,linear in zip(outputs,affine_outputs)
                           for a,b,normal in zip(detailed.positions,linear.positions,detailed.coarse_normals)]
        normal_offset_error=max(abs(component-binding.normal_offset_m)
                                for component,binding in
                                zip(normal_components,plan.bindings*len(states)))
        scalar_error=max(abs(out_value-math.fsum(w*values[i]/n for i,w in
                              zip(SOURCE[binding.source_triangle],binding.numerators)))
                         for pose,render in zip(states,outputs)
                         for values,transferred in ((pose.stretch,render.stretch),(pose.contact,render.contact))
                         for binding,out_value in zip(plan.bindings,transferred))
        continuity=max(norm(sub(a,b)) for r1,r2 in zip(outputs,outputs[1:])
                       for a,b in zip(r1.positions,r2.positions))
        # Matched dyadic samples agree through precision changes, not just
        # original corners. Key by source face and common denominator 4.
        matched=0.
        if previous:
            previous_plan,previous_results=previous
            index={(b.source_triangle,tuple(k*4//n for k in b.numerators)):i
                   for i,b in enumerate(plan.bindings)}
            for i,b in enumerate(previous_plan.bindings):
                key=(b.source_triangle,tuple(k*4//previous_plan.denominator for k in b.numerators))
                j=index[key]
                for old,new in zip(previous_results,outputs):
                    matched=max(matched,norm(sub(old.positions[i],new.positions[j])))
        previous=(plan,outputs)

        metrics[str(n*n)]={"triangles":len(plan.triangles),"render_vertices":len(plan.bindings),
                          "bindings_wall_s":binding_s,"transfer_mean_wall_s":transfer_s,
                          "python_traced_peak_bytes_including_retained_frames":peak_bytes,
                          "affine_tracking_max_error_m":max(affine_error(affine,p,o) for p,o in zip(states,affine_outputs)),
                          "rigid_detail_max_error_m":rigid_error,
                          "seam_max_error_m":max(r.seam_error_m for r in (*outputs,rigid)),
                          "matched_previous_precision_max_error_m":matched,
                          "local_detail_max_displacement_m":offset,
                          "normal_offset_component_max_error_m":normal_offset_error,
                          "min_signed_offset_from_parent_plane_m":min(normal_components),
                          "nominal_scalar_transfer_max_error":scalar_error,
                          "max_adjacent_frame_displacement_m":continuity,
                          "affine_recomputed_normal_angle_max_deg":max(normal_error(affine,r) for r in affine_outputs),
                          "detail_recomputed_vs_coarse_normal_angle_max_deg":max(normal_error(plan,r) for r in outputs)}
    if digest(states)!=start_hash:
        raise Rejected("coarse trajectory modified")
    return {"scope":"authored fixed physical strip; no dynamics or real garment",
            "physical_vertices":len(REST),"physical_triangles":len(SOURCE),"frames":len(states),
            "dt_s":DT,"coarse_state_sha256":start_hash,"render_precision":metrics,
            "incompatible_1mm_seam_normal_offset_hinge_gap_m":
                .001*norm(sub(frame_geometry(states[-1])[0][3],frame_geometry(states[-1])[1][3])),
            "lbs_counterexample":lbs_counterexample()}


if __name__=="__main__":
    print(json.dumps(run(),indent=2,allow_nan=False))
