#!/usr/bin/env python3
"""Read-only continuous registered +forward overlap of bounded PL foot patches."""
import argparse
from dataclasses import dataclass
import json
import math
from pathlib import Path
from toe_gap_diagnostic import Mesh, obj, source, sha, dot, cross, sub, triangle_area, topology

AREA_EPS = 1e-12  # m² projected clipping tolerance, not a fit threshold
SIGN_EPS = 1e-7   # m registered sign tolerance, not a fabric thickness
MAX_PATCHES = 2000


def area(poly):
    return .5*sum(a[0]*b[1]-a[1]*b[0] for a,b in zip(poly,poly[1:]+poly[:1]))


def clip(poly, distance):
    """Convex polygon clip by an affine distance >= 0 (in 2D or 3D)."""
    if not poly:
        return []
    out=[]
    a=poly[-1]
    da=distance(a)
    for b in poly:
        db=distance(b)
        if (da>=0)!=(db>=0):
            t=da/(da-db)
            out.append(tuple(x+t*(y-x) for x,y in zip(a,b)))
        if db>=0:
            out.append(b)
        a,da=b,db
    return out


def intersect(a,b):
    out=list(a)
    for u,v in zip(b,b[1:]+b[:1]):
        out=clip(out,lambda p: (v[0]-u[0])*(p[1]-u[1])-(v[1]-u[1])*(p[0]-u[0]))
        if not out:
            break
    return tuple(out)


def bbox(poly):
    lo=tuple(min(p[d] for p in poly) for d in (0,1))
    hi=tuple(max(p[d] for p in poly) for d in (0,1))
    return lo,hi


def boxes_overlap(a,b):
    return all(a[0][d]<b[1][d] and b[0][d]<a[1][d] for d in (0,1))


@dataclass(frozen=True)
class Frame:
    origin: tuple
    lateral: tuple
    up: tuple
    forward: tuple
    section: float

    @classmethod
    def read(cls,o):
        if o.get("fallback") is not None or not 0 < o.get("confidence",0) <= 1 or o.get("peaks",0)<2:
            return None
        f=cls(tuple(o["origin_m"]),tuple(o["lateral"]),tuple(o["up"]),tuple(o["forward"]),o["section_s_m"])
        if any(len(v)!=3 or not all(math.isfinite(x) for x in v) for v in (f.origin,f.lateral,f.up,f.forward)):
            raise ValueError("invalid frame")
        axes=(f.lateral,f.up,f.forward)
        if any(abs(dot(a,b)-(i==j))>1e-8 for i,a in enumerate(axes) for j,b in enumerate(axes)):
            raise ValueError("nonorthonormal frame")
        lo,hi=o["transition_m"]
        if not all(math.isfinite(x) for x in (lo,hi,f.section)) or not lo<=f.section<=hi or lo>=hi:
            raise ValueError("invalid transition interval")
        return f

    def local(self,p):
        d=sub(p,self.origin)
        return dot(d,self.lateral),dot(d,self.up),dot(d,self.forward)

    def hand(self):
        return dot(cross(self.lateral,self.up),self.forward)


@dataclass(frozen=True)
class Patch:
    face: int
    poly: tuple
    plane: tuple
    bounds: tuple

    def at(self,p):
        a,b,c=self.plane
        return a*p[0]+b*p[1]+c


def patch(face,tri,poly,hand):
    n=cross(sub(tri[1],tri[0]),sub(tri[2],tri[0]))
    if abs(n[2])*.5<=AREA_EPS:
        return None
    if hand*n[2]<=0:
        return None
    xy=tuple(p[:2] for p in poly)
    a=area(xy)
    if abs(a)<=AREA_EPS:
        return None
    if a<0:
        xy=tuple(reversed(xy))
    k,l=-n[0]/n[2],-n[1]/n[2]
    plane=(k,l,tri[0][2]-k*tri[0][0]-l*tri[0][1])
    if not all(math.isfinite(v) for v in plane):
        raise ValueError("nonfinite chart plane")
    return Patch(face,xy,plane,bbox(xy))


def select(mesh,frame,side,ceiling):
    """Explicit #117 neutral chart, distal from observed section; not anatomy."""
    local=tuple(frame.local(p) for p in mesh.vertices)
    patches=[]
    edge_on_or_back=0
    for i,ids in enumerate(mesh.faces):
        tri=tuple(local[k] for k in ids)
        if not all(side*mesh.vertices[k][0]>.005 for k in ids):
            continue
        poly=clip(tri,lambda p:p[2]-frame.section)
        poly=clip(poly,lambda p:ceiling-frame.origin[1]-p[1])
        if len(poly)<3:
            continue
        p=patch(i,tri,poly,frame.hand())
        if p is None:
            edge_on_or_back+=1
        else:
            patches.append(p)
        if len(patches)>MAX_PATCHES:
            raise ValueError("front patch cap exceeded")
    return patches,edge_on_or_back


def ambiguous(patches):
    """Conservative: any positive-area same-surface overlap poisons both entire facets."""
    bad=set()
    for i,a in enumerate(patches):
        for b in patches[i+1:]:
            if boxes_overlap(a.bounds,b.bounds) and area(intersect(a.poly,b.poly))>AREA_EPS:
                bad.update((a.face,b.face))
    return bad


def compare(body,stock):
    bbad,sbad=ambiguous(body),ambiguous(stock)
    known_b=[b for b in body if b.face not in bbad]
    known_s=[s for s in stock if s.face not in sbad]
    known_area=negative_area=near_zero_area=0.
    min_gap=math.inf; max_gap=-math.inf
    worst=None
    pairs=0
    for b in known_b:
        for s in known_s:
            if not boxes_overlap(b.bounds,s.bounds):
                continue
            polygon=intersect(b.poly,s.poly)
            overlap=area(polygon)
            if overlap<=AREA_EPS:
                continue
            pairs+=1
            known_area+=overlap
            def gap(p): return s.at(p)-b.at(p)
            values=tuple((p,gap(p)) for p in polygon)
            for p,g in values:
                if g<min_gap:
                    min_gap=g
                    worst={"body_face":b.face,"stocking_face":s.face,"local_xy_m":p}
                max_gap=max(max_gap,g)
            # Affine half-plane clipping: negative area on the matched projection,
            # independent of sample density or coincident source vertices.
            # Strictly below -SIGN_EPS is negative. At equality, an entire
            # constant-gap polygon belongs only to the inclusive sign band.
            if min(g for _,g in values)<-SIGN_EPS:
                neg=clip(polygon,lambda p:-SIGN_EPS-gap(p))
                negative_area+=max(0.,area(neg))
            zero=clip(clip(polygon,lambda p:gap(p)+SIGN_EPS),lambda p:SIGN_EPS-gap(p))
            near_zero_area+=max(0.,area(zero))
    def metrics(patches,bad,known):
        total=sum(area(p.poly) for p in patches)
        unique=sum(area(p.poly) for p in known)
        if known_area>unique+max(AREA_EPS,unique*1e-9):
            raise ValueError("inconsistent overlap sum; refuse a double-counted projection")
        return {"front_patches":len(patches),"ambiguous_patches":len(bad),
                "summed_projected_area_m2":total,"unambiguous_projected_area_m2":unique,
                "ambiguous_summed_projected_area_m2":max(0.,total-unique),
                "matched_fraction_of_summed_front_area":known_area/total if total else None,
                "unmatched_unambiguous_projected_area_m2":max(0.,unique-known_area)}
    return {"body":metrics(body,bbad,known_b),"stocking":metrics(stock,sbad,known_s),
            "matched_pairs":pairs,"matched_projected_area_m2":known_area,
            "min_registered_forward_gap_m":min_gap if pairs else None,
            "max_registered_forward_gap_m":max_gap if pairs else None,
            "negative_projected_area_m2":negative_area,
            "within_sign_tolerance_area_m2":near_zero_area,"minimum_witness":worst,
            "status":"partial_registered_overlap" if pairs else "unknown_no_unique_overlap"}


def observe(body,stock,meta):
    if meta.get("units")!="m":
        raise ValueError("expected metre-space frames")
    ceiling=meta["height_ceiling_m"]
    if not math.isfinite(ceiling) or not 0.<ceiling<.5:
        raise ValueError("invalid explicit neutral height gate")
    result={}
    # #118 topology observations are reported, not used as whole enclosure proof.
    result["topology"]={k:topology(m,sum(triangle_area(m.triangle(f))*2<=1e-15 for f in m.faces))
                         for k,m in (("body",body),("stocking",stock))}
    for side,name in ((1,"left"),(-1,"right")):
        o=meta[name]
        frame=Frame.read(o)
        if frame is None:
            result[name]={"status":"unknown_unreliable_observation","fallback":o.get("fallback")}
            continue
        # Only actual neutral Y-up source fixtures; no arbitrary external pose.
        if any(abs(x-y)>1e-8 for x,y in zip(frame.up,(0.,1.,0.))):
            raise ValueError("expected neutral Y-up fixture frame")
        b,bc=select(body,frame,side,ceiling)
        s,sc=select(stock,frame,side,ceiling)
        result[name]=compare(b,s)
        result[name]["edge_on_or_back_facing_clipped"]={"body":bc,"stocking":sc}
    return result


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture",type=Path)
    parser.add_argument("--negative-standard-left-2mm",action="store_true",
                        help="In-memory directional shift negative; never saves modified geometry")
    args=parser.parse_args()
    d=args.fixture
    snapshot=json.loads(source(d/"snapshot.json"))
    files={f:source(d/f) for f in ("body.obj","stocking-lod0.obj","frames.json","recipe.rsk.json")}
    for f,data in files.items():
        if sha(data)!=snapshot["hashes"].get(f):
            raise ValueError("fixture SHA mismatch: "+f)
    meta=json.loads(files["frames.json"])
    if snapshot.get("fixture")!=meta.get("fixture"):
        raise ValueError("fixture name mismatch")
    body,stock=obj(files["body.obj"]),obj(files["stocking-lod0.obj"])
    if args.negative_standard_left_2mm:
        if meta["fixture"]!="standard":
            raise ValueError("negative control specified only for the standard fixture")
        frame=Frame.read(meta["left"])
        if frame is None:
            raise ValueError("negative control requires the supported observation")
        # Same lateral/up projection; -2 mm only in registered forward on
        # selected left-side vertices. This is a mutant, not a cloth fit.
        shifted=tuple(tuple(q-.002*d for q,d in zip(p,frame.forward))
                      if p[0]>.005 else p for p in stock.vertices)
        stock=Mesh(shifted,stock.faces)
    report=observe(body,stock,meta)
    print(json.dumps({"scope":"Partial registered forward projection overlap, not Euclidean gap/enclosure",
                      "area_tolerance_m2":AREA_EPS,"sign_tolerance_m":SIGN_EPS,
                      "negative_standard_left_2mm":args.negative_standard_left_2mm,
                      "snapshot":snapshot,"observations":report},indent=2,allow_nan=False))


if __name__=="__main__":
    main()
