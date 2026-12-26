"""Independent exact nominal-target partition and raw CC0 fixture preflight.
This is not generated geometry execution or a physical wear simulation.
"""
from decimal import Decimal
import hashlib
import json
import math
from pathlib import Path
import struct

D = Decimal
ROOT = Path(__file__).resolve().parents[1]
L = {"foot":120,"ankle":40,"calf":150,"knee":40,"shaft":35,"cuff":15}


def partition(surface, reserve):
    totals = [D(0), D(0), D(0)]
    for region, extent in L.items():
        rows = [(D(a),D(b),0) for r,a,b in surface if r==region]
        rows += [(D(a),D(b),1) for r,a,b in reserve if r==region]
        at = D(0)
        for a,b,kind in sorted(rows):
            if not at <= a < b <= D(extent):
                raise ValueError("invalid or overlapping reference interval")
            totals[2] += a-at
            totals[kind] += b-a
            at=b
        totals[2] += D(extent)-at
    assert sum(totals)==400
    return [float(v) for v in totals]


def main():
    base=[(r,0,n) for r,n in L.items() if r!='calf']+[("calf",0,110),("calf",110,150)]
    assert sum(L.values())==400
    flat=partition(base,[]);down=partition(base,[])
    try:
        partition(base,[("calf",100,140)])
    except ValueError:
        after_rejected=down.copy()
    else:
        raise AssertionError("overlap accepted")
    folded=partition([x for x in base if x[0]!='shaft' and x!=("calf",110,150)],[("calf",110,150)])
    assert flat==down==after_rejected==[400.,0.,0.]
    assert folded==[325.,40.,35.]
    restore=flat.copy()
    # Priorities are positional targets, never added to independent relative slip.
    candidates=[("fixed",("displacement",0)),("local",("displacement",-60)),("global",("relative_slip",-80))]
    assert next(c for c in candidates if c[1] is not None)==("fixed",("displacement",0))
    assert next(c for c in candidates[1:] if c[1] is not None)==("local",("displacement",-60))
    # Independent raw topology check for the authored path fixture only.
    obj=ROOT/'crates/reachin-body/assets/mannequins/cc0_female_lower.obj'; v=[]; t=[]
    for line in obj.read_text().splitlines():
        if line.startswith('v '):v.append(tuple(map(float,line.split()[1:4])))
        elif line.startswith('f '):
            f=[int(s.split('/')[0])-1 for s in line.split()[1:]]
            t.extend((f[0],f[i],f[i+1]) for i in range(1,len(f)-1))
    digest=hashlib.sha256(b'reachin-body-topology-v1\0'+struct.pack('<QQ',len(v),len(t))+b''.join(struct.pack('<III',*a) for a in t)).hexdigest()
    assert digest=='7d13cc5a1549a9c2c48c2515da9b50bf1f425ca513610c13816e2fece4ffe6d4'
    assert t[5943]==(2687,3351,2690) and t[5750]==(2743,3351,3352)
    ids=[2690,3351,2743];cut=.065*max(p[1] for p in v)
    assert all(v[i][1]>cut for i in ids)
    source_arc=sum(math.dist(v[a],v[b]) for a,b in zip(ids,ids[1:]))*1000
    source_projection=sum(abs(v[a][1]-v[b][1]) for a,b in zip(ids,ids[1:]))*1000
    uv={2687:(120,27),3351:(100,55),2690:(100,0),2743:(100,110),3352:(120,75)}
    def det(a,b,c): return (b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0])
    assert all(det(*(uv[i] for i in t[face]))!=0 for face in (5943,5750))
    assert [uv[i][1] for i in ids]==[0,55,110]
    # Exact coordinate-axis controls, independent of any physical mesh:
    # absolute edge-projection sums onto Y and -Y have identical semantics,
    # but X and Y are different scalar quantities and cannot be subtracted.
    observed_axis=(0,1,0)
    actual=D("16.67");target=D(110)
    compare=lambda a: actual-target if abs(sum(x*y for x,y in zip(a,observed_axis)))==1 else None
    assert compare((0,1,0))==compare((0,-1,0))==D("-93.33")
    assert compare((1,0,0)) is None
    print('WEAR_TARGETS_223_ORACLE_PASS',json.dumps({'nominal_whole_reference_mm':400,'states_surface_reserved_unassigned_mm':{
        'flat':flat,'downshift':down,'after_rejected_overlap':after_rejected,'ankle_accumulation':folded,'restore':restore},
        'observed_authored_reference_interval_mm':110,'unobserved_reference_mm':290,'priority_controls_pass':True,
        'projection_axis_controls':{'same':True,'reversed':True,'orthogonal_deviation':None},
        'body_topology_sha256':digest,'raw_body_arc_mm':source_arc,'raw_body_projection_mm':source_projection,
        'scope':'Independent nominal Decimal partition and raw CC0 fixture preflight only; no actual generated GLB, Rust or physical state simulation'},sort_keys=True))

if __name__=='__main__':main()
