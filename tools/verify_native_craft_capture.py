"""Independently decode the fixed #195 camera witness with OpenEXR/NumPy."""
import argparse
import copy
import hashlib
import json
import math
from pathlib import Path

import numpy as np
import OpenEXR

import native_craft_fixture as cf

SEEDS = (17, 59)
CELL = 40


def sha(path):
    with Path(path).open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()


def expected_captures():
    yield "tint",False,17,1,0
    for angle in cf.ANGLES:
        yield "alpha",False,17,1,angle
        for seed in SEEDS:
            yield "direct",True,seed,128,angle
        if angle in (0,75):
            for seed in SEEDS:
                yield "full",False,seed,64,angle
                yield "full",True,seed,64,angle


def read_frame(out, entry, expected_entry, count, fixture_sha):
    route, white, seed, spp, angle=expected_entry
    name=f"{route}-{int(white)}-s{seed}-a{angle}.exr"
    note=f"reachin.craft-coupon.v1:{route}:{white}:{seed}:{spp}:{angle}:{fixture_sha}"
    cf.require((entry["route"],entry["white"],entry["seed"],entry["samples"],entry["angle"])==expected_entry
               and entry["file"]==name and entry["stamp"]==note,"capture role differs")
    path=out/name
    cf.require(path.is_file() and not path.is_symlink() and sha(path)==entry["sha256"],
               "missing or wrong EXR")
    image=OpenEXR.File(str(path),separate_channels=True)
    header=image.header()
    cf.require(header.get("Note")==note and str(header.get("cycles.ViewLayer.samples"))==str(spp),
               "actual EXR role/sample differs")
    channel=image.channels()
    rgb=np.stack([channel[k].pixels for k in "RGB"],axis=-1)[::-1]
    w=CELL*(count+1)
    h=CELL*(len(cf.CASES)+1)
    cf.require(entry["resolution"]==[w,h] and rgb.shape==(h,w,3)
               and rgb.dtype==np.float32 and np.isfinite(rgb).all()
               and tuple(header["dataWindow"][0])==(0,0)
               and np.array_equal(header["dataWindow"],header["displayWindow"]),"bad Float32 EXR grid")
    sampled=[]
    observed=entry["sample_pixels_xy_bottom_up"]
    cf.require(len(observed)==count*len(cf.CASES),"wrong ROI count")
    for i,(x,y) in enumerate(observed):
        fit_x=w/2+CELL*(i%count-(count-1)/2)*math.cos(math.radians(angle))
        fit_y=h/2+CELL*((len(cf.CASES)-1)/2-i//count)
        cf.require(type(x) is int and type(y) is int and abs(x-fit_x)<=1.01 and abs(y-fit_y)<=1.01
                   and 2<=x<w-2 and 2<=y<h-2,"camera ROI does not match independent orthographic projection")
        sampled.append(rgb[y-2:y+2,x-2:x+2].mean(axis=(0,1)))
    sampled=np.asarray(sampled)
    cf.require(np.allclose(sampled,np.asarray(entry["linear_rgb"]),atol=2e-7,rtol=0.),
               "raw EXR readback differs")
    return sampled


def negative_controls(cases):
    failures=[]
    def refuse(name, action):
        try:
            action()
        except ValueError:
            failures.append(name)
        else:
            raise ValueError("bad fixture accepted: "+name)
    def mutate(case, col, index, value, cross=False):
        m,p=cases[case]
        p=p.copy()
        p[index,col]=value
        if cross:
            return cf.cross_validate({**cases,case:(m,p)})
        return cf.validate(case,m,p)
    plain=cases["plain"][1]
    covered=int(np.flatnonzero(plain[:,cf.C]>0.)[0])
    bare=int(np.flatnonzero(plain[:,cf.C]==0.)[0])
    refuse("packed alpha twice", lambda: mutate("half-aperture",cf.A,covered,10))
    refuse("unknown yarn role", lambda: mutate("plain",cf.ROLE,covered,2))
    refuse("alpha on a geometric pore", lambda: mutate("plain",cf.A,bare,1))
    refuse("over-allocated coverage", lambda: mutate("plain",cf.F,covered,1.))
    refuse("disabled tint differs", lambda: mutate("disabled",cf.RED,covered,.7,True))
    refuse("print support differs", lambda: mutate("print",cf.C,covered,.5,True))
    refuse("equivalent aperture reclassified geometry",lambda: mutate("half-aperture",cf.G,covered,0.,True))
    return failures


def verify(out, fixture, fixture_sha, receipt_sha):
    cases=cf.load(fixture,fixture_sha)
    rpath=out/"receipt.json"
    cf.require(rpath.is_file() and not rpath.is_symlink() and 0<rpath.stat().st_size<=2*1024**2
               and sha(rpath)==receipt_sha,"receipt digest differs")
    r=json.loads(rpath.read_text())
    cf.require(r["schema"]==1 and r["fixture_sha256"]==fixture_sha
               and r["blend_sha256"]==sha(out/"certified-local-craft.blend")
               and r["cases"]==list(cf.CASES),"fixture or blend identity differs")
    pixels=r["texels"]
    cf.require(pixels==cf.observation_indices(cases),"texel inventory differs")
    expected=np.concatenate([v[1][pixels] for v in cases.values()])
    observed={}
    expected_order=list(expected_captures())
    cf.require(len(r["captures"])==len(expected_order)==18,"raw capture inventory differs")
    for entry, key in zip(r["captures"],expected_order):
        observed[key]=read_frame(out,entry,key,len(pixels),fixture_sha)
    cf.require(set(p.name for p in out.glob("*.exr"))=={e["file"] for e in r["captures"]},
               "unlisted EXR")
    e=observed["tint",False,17,1,0]
    cf.require(np.max(abs(e-cf.byte(expected[:,cf.RED:cf.BLUE+1])/255.))<2e-5,"linear tint readback differs")
    alpha_err=direct_err=0.
    full={}
    for angle,col in zip(cf.ANGLES,(cf.A0,cf.A45,cf.A75)):
        a=observed["alpha",False,17,1,angle]
        alpha_err=max(alpha_err,float(np.max(abs(a-expected[:,col:col+1]))))
        pair=[]
        for seed in SEEDS:
            x=observed["direct",True,seed,128,angle]
            direct_err=max(direct_err,float(np.max(abs(x-(1.-expected[:,col:col+1])))))
            cf.require(np.allclose(x[expected[:,col]==0.],1.,atol=3e-6,rtol=0.),"direct geometric pore leaked")
            pair.append(x)
            if angle in (0,75):
                black=observed["full",False,seed,64,angle]
                white=observed["full",True,seed,64,angle]
                cf.require(np.allclose(black[expected[:,col]==0.],0.,atol=3e-6,rtol=0.)
                           and np.allclose(white[expected[:,col]==0.],1.,atol=3e-6,rtol=0.),"full pure opening leaked")
                full[f"{angle}/{seed}"]=float(np.max(abs(white-black-(1.-expected[:,col:col+1]))))
        cf.require(np.max(abs(pair[0]-pair[1]))<2e-5,
                   "independent repeat check failed")
    cf.require(alpha_err<2e-5 and direct_err<2e-5,"native camera differs from checked V1")
    cf.require(abs(direct_err-r["direct_max_absolute_error"])<2e-7
               and all(abs(v-r["full_backing_minus_direct_max"][k])<2e-7 for k,v in full.items()),
               "receipt summary differs")
    failures=negative_controls(cases)
    # Reject relabelled actual frames and transplanted ROIs independently.
    entry=copy.deepcopy(r["captures"][0])
    entry["seed"]=59
    for name,bad in (("role/seed substitution",entry),):
        try: read_frame(out,bad,expected_order[0],len(pixels),fixture_sha)
        except ValueError: failures.append(name)
        else: raise ValueError("misbound actual frame accepted")
    entry=copy.deepcopy(r["captures"][0])
    entry["sample_pixels_xy_bottom_up"][0][0]+=4
    try: read_frame(out,entry,expected_order[0],len(pixels),fixture_sha)
    except ValueError: failures.append("ROI transplant")
    else: raise ValueError("wrong geometric ROI accepted")
    return dict(cases=len(cases),texel_witnesses=len(pixels)*len(cases),captures=len(observed),
                alpha_error=alpha_err,direct_error=direct_err,full_backing_minus_direct=full,
                rejected=failures)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--fixture",type=Path,required=True)
    p.add_argument("--fixture-sha256",required=True)
    p.add_argument("--receipt-sha256",required=True)
    p.add_argument("--captures",type=Path,required=True)
    args=p.parse_args()
    print(json.dumps(verify(args.captures,args.fixture,args.fixture_sha256,args.receipt_sha256),indent=2))
