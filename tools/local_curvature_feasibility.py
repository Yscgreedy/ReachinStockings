"""#110B read-only local curvature trial on hash-pinned neutral CC0 snapshots."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
import json
import math
from pathlib import Path
import statistics
import time

from toe_gap_diagnostic import (
    Surface, add, cross, dot, norm2, obj, point_triangle2, scale, sha,
    source, stats_mm, sub, triangle_bounds,
)

MANIFEST_SHA = {
    "standard": "c0186a68f679f663fd8552c5549c5f10410087073b04f30a4a9f36817ff4a795",
    "generic": "5da82d2a06770ef1d2b86fbb1057acab58b2927ea9200d5ab8b40d6cc5b53636",
    "athletic": "f9387e06e517a9fe3786425c7eb8204447f7d8bbeeddea4e1dff2182cfadad78",
}
LEVEL = 4
ANCHOR_Y = (.32, .40, .48)
SAT_EPS = 1e-8
MIN_GAP = .0001
MAX_MOVE = .0015
MAX_GAP_INCREASE = .0005
FIT_MAX_RMS = .0015
FIT_MAX_RESIDUAL = .004
CHART_Z_LIMIT = .03


class Rejected(ValueError):
    def __init__(self,reason,details=None):
        super().__init__(reason)
        self.details=details or {}


def norm(v):
    return math.sqrt(norm2(v))


def unit(v):
    r = norm(v)
    if not math.isfinite(r) or r < 1e-12:
        raise Rejected("degenerate source frame")
    return scale(v, 1/r)


def blend(points, weights):
    return tuple(sum(w*p[i] for p,w in zip(points,weights)) for i in range(len(points[0])))


def rms(values):
    return math.sqrt(math.fsum(v*v for v in values)/len(values))


def overlap(a,b,eps=SAT_EPS):
    return all(x0<=y1+eps and y0<=x1+eps for x0,x1,y0,y1 in zip(*a,*b))


def aabb_ids(surface, bounds):
    stack=[surface.tree]
    while stack:
        node=stack.pop()
        if not overlap(node.bounds,bounds):
            continue
        if node.ids:
            for i in node.ids:
                if overlap(triangle_bounds(surface.triangles[i]),bounds):
                    yield i
        else:
            stack.extend(node.children)


def possible_intersection(a,b):
    """Conservative separation test: no separating axis => possible contact/overlap."""
    if not overlap(triangle_bounds(a),triangle_bounds(b)):
        return False
    ae=[sub(a[(i+1)%3],a[i]) for i in range(3)]
    be=[sub(b[(i+1)%3],b[i]) for i in range(3)]
    an,bn=cross(ae[0],ae[1]),cross(be[0],be[1])
    if min(norm(an),norm(bn))<1e-12:
        return True
    axes=[an,bn]+[cross(x,y) for x in ae for y in be]
    axes += [cross(an,e) for e in ae]+[cross(bn,e) for e in be]
    for axis in axes:
        length=norm(axis)
        if length<1e-14:
            continue
        # Translate before projection to reduce cancellation.
        axis=scale(axis,1/length)
        pa=[dot(sub(p,a[0]),axis) for p in a]
        pb=[dot(sub(p,a[0]),axis) for p in b]
        if max(pa)<min(pb)-SAT_EPS or max(pb)<min(pa)-SAT_EPS:
            return False
    return True


def collisions(triangles, target, ignore=frozenset()):
    tested=possible=0
    for tri in triangles:
        for i in aabb_ids(target,triangle_bounds(tri)):
            if i in ignore:
                continue
            tested+=1
            possible+=possible_intersection(tri,target.triangles[i])
    return {"aabb_pairs":tested,"possible_or_uncertain_pairs":possible}


@dataclass(frozen=True)
class Frame:
    center: tuple
    u: tuple
    v: tuple
    normal: tuple
    radius: float

    @classmethod
    def from_triangle(cls, tri):
        a,b,c=tri
        center=blend(tri,(1/3,)*3)
        u=unit(sub(b,a))
        normal=unit(cross(sub(b,a),sub(c,a)))
        v=cross(normal,u)
        radius=max(.025,min(.065,2.5*max(norm(sub(p,center)) for p in tri)))
        return cls(center,u,v,normal,radius)

    def local(self,p):
        d=sub(p,self.center)
        return dot(d,self.u)/self.radius,dot(d,self.v)/self.radius,dot(d,self.normal)

    def world(self,q):
        x,y,z=q
        return add(self.center,add(add(scale(self.u,x*self.radius),scale(self.v,y*self.radius)),scale(self.normal,z)))


def features(p):
    x,y=p[:2]
    return (1.,x,y,x*x,x*y,y*y)


def linear_solve(rows, rhs, weights):
    a=[[math.fsum(w*r[i]*r[j] for r,w in zip(rows,weights)) for j in range(6)] +
       [math.fsum(w*r[i]*z for r,z,w in zip(rows,rhs,weights))] for i in range(6)]
    pivots=[]
    for k in range(6):
        pivot=max(range(k,6),key=lambda i:abs(a[i][k]))
        a[k],a[pivot]=a[pivot],a[k]
        value=a[k][k]
        if abs(value)<1e-8:
            raise Rejected("ill-conditioned local fit")
        pivots.append(abs(value))
        a[k]=[v/value for v in a[k]]
        for j in range(6):
            if j!=k:
                factor=a[j][k]
                a[j]=[x-factor*y for x,y in zip(a[j],a[k])]
    ratio=min(pivots)/max(pivots)
    if ratio<1e-6:
        raise Rejected("ill-conditioned local fit")
    return tuple(r[-1] for r in a),ratio


def robust_fit(points):
    if len(points)<12:
        raise Rejected("insufficient local fit samples",{"fit_samples":len(points)})
    rows=[features(p) for p in points]
    z=[p[2] for p in points]
    weights=[1.]*len(points)
    for _ in range(4):
        c,ratio=linear_solve(rows,z,weights)
        residual=[abs(dot(c,row)-h) for row,h in zip(rows,z)]
        threshold=max(.00025,2.0*statistics.median(residual))
        weights=[min(1.,threshold/r) if r else 1. for r in residual]
    return c,{"fit_samples":len(points),"pivot_ratio":ratio,
              "vertex_residual_rms_mm":1000*rms(residual),"vertex_residual_max_mm":1000*max(residual)}


def cross2(a,b,c):
    return (b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0])


def hull(points):
    points=sorted(set(p[:2] for p in points))
    def half(seq):
        h=[]
        for p in seq:
            while len(h)>=2 and cross2(h[-2],h[-1],p)<=1e-12:
                h.pop()
            h.append(p)
        return h
    return half(points)[:-1]+half(reversed(points))[:-1]


def hull_contains(points,q):
    return len(points)>=3 and all(cross2(a,b,q)>=-1e-10 for a,b in zip(points,points[1:]+points[:1]))


def chart_height(q, local_triangles):
    x,y=q[:2]
    hits=[]
    for tri,aligned in local_triangles:
        a,b,c=tri
        if not (min(p[0] for p in tri)-1e-9<=x<=max(p[0] for p in tri)+1e-9
                and min(p[1] for p in tri)-1e-9<=y<=max(p[1] for p in tri)+1e-9):
            continue
        den=cross2(a,b,c)
        if abs(den)<1e-12:
            raise Rejected("unknown degenerate chart projection")
        wb=cross2(a,q,c)/den
        wc=cross2(a,b,q)/den
        wa=1-wb-wc
        if min(wa,wb,wc)<-1e-9:
            continue
        z=wa*a[2]+wb*b[2]+wc*c[2]
        if abs(z)>CHART_Z_LIMIT:
            continue
        if not aligned:
            raise Rejected("unknown chart orientation")
        if not any(abs(z-h)<=1e-7 for h in hits):
            hits.append(z)
    if len(hits)!=1:
        raise Rejected("unknown or multiple local chart hits")
    return hits[0]


def neighborhood(frame, body, corners):
    reach=frame.radius+CHART_Z_LIMIT
    box=tuple(p-reach for p in frame.center),tuple(p+reach for p in frame.center)
    points=set()
    holdout=[]
    local_triangles=[]
    for i in sorted(aabb_ids(body,box)):
        tri=body.triangles[i]
        normal=unit(cross(sub(tri[1],tri[0]),sub(tri[2],tri[0])))
        aligned=dot(normal,frame.normal)>.65
        local=tuple(frame.local(p) for p in tri)
        local_triangles.append((local,aligned))
        if not aligned:
            continue
        for p in local:
            if p[0]**2+p[1]**2<=1. and abs(p[2])<=CHART_Z_LIMIT:
                points.add(p)
        q=blend(local,(1/3,)*3)
        if q[0]**2+q[1]**2<=1. and abs(q[2])<=CHART_Z_LIMIT:
            holdout.append(q)
    points=sorted(points)
    if not all(hull_contains(hull(points),q) for q in corners):
        raise Rejected("local fit would extrapolate",{"fit_samples":len(points)})
    c,stats=robust_fit(points)
    if len(holdout)<8:
        raise Rejected("insufficient face-centroid fit check",{"fit":stats,"centroid_checks":len(holdout)})
    residual=[dot(c,features(p))-p[2] for p in holdout]
    stats.update(centroid_checks=len(holdout),centroid_residual_rms_mm=1000*rms(residual),
                 centroid_residual_max_mm=1000*max(map(abs,residual)),radius_mm=1000*frame.radius)
    if max(stats["vertex_residual_rms_mm"],stats["centroid_residual_rms_mm"])>1000*FIT_MAX_RMS or max(
            stats["vertex_residual_max_mm"],stats["centroid_residual_max_mm"])>1000*FIT_MAX_RESIDUAL:
        raise Rejected("local body fit residual too large",{"fit":stats})
    return c,stats,local_triangles


def fixture_grid():
    # One source face, #111 dyadic mapping convention; all perimeter nodes
    # are unchanged, so no neighboring triangle/UV/seam needs to be edited.
    n=LEVEL
    weights=[((n-i-j)/n,i/n,j/n) for i in range(n+1) for j in range(n+1-i)]
    ids={w:i for i,w in enumerate(weights)}
    def idx(i,j):
        return ids[((n-i-j)/n,i/n,j/n)]
    faces=[]
    for i in range(n):
        for j in range(n-i):
            faces.append((idx(i,j),idx(i+1,j),idx(i,j+1)))
            if i+j+2<=n:
                faces.append((idx(i+1,j),idx(i+1,j+1),idx(i,j+1)))
    return weights,faces


def patch(corners,c):
    weights,faces=fixture_grid()
    linear=[blend(corners,w) for w in weights]
    base_heights=[dot(c,features(p)) for p in corners]
    targets=[dot(c,features(p))-dot(base_heights,w) for p,w in zip(linear,weights)]
    curved=[p if min(w)==0 else (p[0],p[1],p[2]+dz) for p,w,dz in zip(linear,weights,targets)]
    movement=max(abs(b[2]-a[2]) for a,b in zip(linear,curved))
    if movement>MAX_MOVE:
        raise Rejected("bounded reconstruction displacement exceeded",{"movement_max_mm":1000*movement})
    if any(a!=b for a,b,w in zip(linear,curved,weights) if min(w)==0):
        raise Rejected("fixed edge changed")
    return weights,faces,linear,curved,base_heights


def sample_patch(points,weights,faces):
    samples=list(zip(points,weights))
    samples.extend((blend([points[i] for i in f],(1/3,)*3),
                    blend([weights[i] for i in f],(1/3,)*3)) for f in faces)
    return samples


def world_patch_point(tri, frame, local, weights):
    # Preserve the original affine position bit-for-bit for zero offsets;
    # avoid a world -> local -> world round trip on frozen patch edges.
    base=blend(tri,weights)
    return base if local[2]==0 else add(base,scale(frame.normal,local[2]))


def samples_metrics(tri,frame,points,weights,faces,body,chart,c,base_heights,corner_gaps):
    world_vertices=tuple(world_patch_point(tri,frame,p,w) for p,w in zip(points,weights))
    world_tri=[tuple(world_vertices[i] for i in f) for f in faces]
    signs=Counter()
    signed=[]; matched=[]; gap_error=[]; fit_error=[]; reverse=[]; fit_residual=[]
    for p,w in sample_patch(points,weights,faces):
        z=chart_height(p,chart)
        body_point=frame.world((p[0],p[1],z))
        world=world_patch_point(tri,frame,p,w)
        distance=body.distance(world)
        tag="on_surface" if distance<=1e-7 else body.inside(world)
        signs[tag]+=1
        if tag in ("inside","outside","on_surface"):
            signed.append(-distance if tag=="inside" else distance if tag=="outside" else 0.)
        matched.append(p[2]-z)
        gap_error.append(p[2]-z-dot(corner_gaps,w))
        target=dot(c,features(p))-dot(base_heights,w)
        fit_error.append(p[2]-target)
        fit_residual.append(dot(c,features(p))-z)
        reverse.append(math.sqrt(min(point_triangle2(body_point,tri) for tri in world_tri)))
    return {
        "samples":len(matched),"sign_counts":dict(signs),
        "signed_known_euclidean_mm":stats_mm(signed),"signed_known_min_m":min(signed,default=None),
        "signed_known_max_m":max(signed,default=None),
        "registered_forward_gap_mm":stats_mm(matched),
        "registered_gap_corner_target_rms_mm":1000*rms(gap_error),
        "local_fitted_target_rms_mm":1000*rms(fit_error),
        "fit_vs_actual_chart_samples_rms_mm":1000*rms(fit_residual),
        "reverse_local_patch_unsigned_mm":stats_mm(reverse),
    },world_tri


def eligible_faces(mesh,side):
    copies=Counter(mesh.vertices)
    edges=Counter()
    fans=defaultdict(list)
    for i,face in enumerate(mesh.faces):
        for v in face:
            fans[v].append(i)
        for a,b in zip(face,(face[1],face[2],face[0])):
            edges[tuple(sorted((a,b)))]+=1
    eligible=[]
    for i,face in enumerate(mesh.faces):
        tri=mesh.triangle(face)
        if not all(.25<=p[1]<=.55 and p[0]*side>=.04 and copies[p]==1 for p in tri):
            continue
        if any(edges[tuple(sorted(e))]!=2 for e in zip(face,(face[1],face[2],face[0]))):
            continue
        if not all(.22<=mesh.vertices[v][1]<=.58 and mesh.vertices[v][0]*side>=.03
                   for x in face for j in fans[x] for v in mesh.faces[j]):
            continue
        a,b,c=tri
        n=cross(sub(b,a),sub(c,a))
        area=.5*norm(n)
        if area<1e-5 or side*n[0]/(2*area)<.6:
            continue
        eligible.append((i,blend(tri,(1/3,)*3)[1]))
    return eligible


def trial(stock,body,source_face,stock_surface):
    tri=stock.triangle(stock.faces[source_face])
    frame=Frame.from_triangle(tri)
    corners=tuple(frame.local(p) for p in tri)
    # The original triangle is coplanar in this local system. Restore its
    # exact zero plane rather than interpretting roundoff as curvature.
    corners=tuple((p[0],p[1],0.) for p in corners)
    result={"face":source_face,"centroid_m":frame.center}
    try:
        c,fit,chart=neighborhood(frame,body,corners)
        result["fit"]=fit
        corner_gaps=[-chart_height(p,chart) for p in corners]
        weights,faces,linear,curved,base_heights=patch(corners,c)
        result["movement_max_mm"]=1000*max(abs(a[2]-b[2]) for a,b in zip(linear,curved))
        # Keep actual original edge/corner coordinates in the comparison:
        # affine blending of the original triangle is the reference, and
        # reconstructed displacements are only along its fixed normal.
        allowed_incident={i for i,f in enumerate(stock.faces) if set(f)&set(stock.faces[source_face])}
        result["incident_stocking_faces_excluded_from_intersection_check"]=len(allowed_incident)
        for name,points in (("linear",linear),("curved",curved)):
            metrics,world_tri=samples_metrics(tri,frame,points,weights,faces,body,chart,c,base_heights,corner_gaps)
            result[name]=metrics
            if any(dot(cross(sub(f[1],f[0]),sub(f[2],f[0])),frame.normal)<=0 for f in world_tri):
                raise Rejected("folded child")
            metrics["body_intersection_check"]=collisions(world_tri,body)
            metrics["nonincident_sock_intersection_check"]=collisions(world_tri,stock_surface,allowed_incident)
        a,b=result["linear"],result["curved"]
        for name,m in (("linear",a),("curved",b)):
            if m["sign_counts"]!={"outside":m["samples"]}:
                raise Rejected(name+" signed sample unknown or not outside")
            if m["signed_known_min_m"]<MIN_GAP:
                raise Rejected(name+" signed sample below diagnostic gap floor")
            if (m["body_intersection_check"]["possible_or_uncertain_pairs"] or
                    m["nonincident_sock_intersection_check"]["possible_or_uncertain_pairs"]):
                raise Rejected(name+" possible intersection")
        if b["signed_known_max_m"]>a["signed_known_max_m"]+MAX_GAP_INCREASE:
            raise Rejected("sample gap envelope increased")
        result["status"]="passes_local_diagnostic"
    except Rejected as e:
        result["status"]="fallback"
        result["reason"]=str(e)
        result.update(e.details)
    return result


def analyze(directory,name):
    snap_bytes=source(directory/"snapshot.json",64<<10)
    if sha(snap_bytes)!=MANIFEST_SHA[name]:
        raise ValueError("snapshot manifest SHA mismatch")
    snap=json.loads(snap_bytes)
    payload={}
    for file,expected in snap["hashes"].items():
        data=source(directory/file)
        if sha(data)!=expected:
            raise ValueError("snapshot content SHA mismatch: "+file)
        payload[file]=data
    if snap["pose"]!="neutral prepared (unskinned) ABI LOD0" or snap["fixture"]!=name or not snap["topology_matches"]:
        raise ValueError("unsupported snapshot provenance")
    if json.loads(payload["frames.json"])["units"]!="m":
        raise ValueError("snapshot units mismatch")
    body=Surface(obj(payload["body.obj"]))
    stock=obj(payload["stocking-lod0.obj"])
    if (len(stock.vertices),len(stock.faces))!=(snap["vertices"],snap["triangles"]):
        raise ValueError("snapshot mesh count mismatch")
    stock_surface=Surface(stock)
    results=[]
    counts={}
    start=time.perf_counter()
    for side in (-1,1):
        eligible=eligible_faces(stock,side)
        counts[str(side)]=len(eligible)
        picked=set()
        for anchor in ANCHOR_Y:
            choices=[item for item in eligible if item[0] not in picked]
            if not choices:
                results.append({"status":"fallback","reason":"no pre-screened face","side":side,"anchor_y_m":anchor})
                continue
            face,_=min(choices,key=lambda p:(abs(p[1]-anchor),p[0]))
            picked.add(face)
            results.append({"side":side,"anchor_y_m":anchor,**trial(stock,body,face,stock_surface)})
    return {"fixture":name,"manifest_sha256":MANIFEST_SHA[name],"snapshot_hashes":snap["hashes"],
            "caller_build_id":snap["caller_build_id"],"library_sha256":snap["library_sha256"],
            "pose":snap["pose"],"stocking_triangles":len(stock.faces),"body_audit":body.audit,
            "stocking_audit":stock_surface.audit,"eligible_faces":counts,"trials":results,
            "status_counts":dict(Counter(r["status"] for r in results)),
            "trial_wall_s":time.perf_counter()-start}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures",type=Path,required=True)
    parser.add_argument("--fixture",choices=tuple(MANIFEST_SHA)+("all",),default="all")
    args=parser.parse_args()
    names=MANIFEST_SHA if args.fixture=="all" else (args.fixture,)
    print(json.dumps({n:analyze(args.fixtures/n,n) for n in names},indent=2,allow_nan=False))


if __name__=="__main__":
    main()
