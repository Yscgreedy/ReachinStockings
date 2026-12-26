"""Independent #218 chart/reference/area accounting oracle; no Rust runtime claim."""
from decimal import Decimal, localcontext
import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
D = Decimal
TOL = 1e-9


def close(a, b):
    a, b = float(a), float(b)
    error = abs(a - b) / max(1., abs(b))
    assert math.isfinite(error) and error <= TOL, (a, b)
    return error


def complement(length, intervals):
    prev, mapped, gaps = D(0), D(0), []
    for a, b in intervals:
        assert D(0) <= prev <= a < b <= length
        if a > prev:
            gaps.append((prev, a))
        mapped += b - a
        prev = b
    if prev < length:
        gaps.append((prev, length))
    unresolved = sum((b - a for a, b in gaps), D(0))
    assert mapped + unresolved == length
    return mapped, unresolved, gaps


def verify_coverage_area(source_area, mapped_areas, complete):
    """Known whole coverage is an identity; partial coverage only a lower bound."""
    known = sum(mapped_areas, D(0))
    if all(complete):
        return known == source_area, known
    return known <= source_area, None


def verify_quantities(rows, feed_totals, garment_total):
    """Independent exact oracle for used active/unused length and retained mass."""
    def total(values):
        return None if any(v is None for v in values) else sum(values, D(0))
    for feed in rows:
        for active, length, mass in feed:
            if active:
                if (length is not None and length <= 0) or (mass is not None and mass <= 0):
                    return False
            elif length is not None or mass != 0:
                return False
    return ([total([mass for _,_,mass in feed]) for feed in rows] == feed_totals
            and total([mass for feed in rows for _,_,mass in feed]) == garment_total)


def review_controls():
    assert verify_coverage_area(D(60), [D(5)]*6, [True]*6) == (False, D(30))
    assert verify_coverage_area(D(60), [D(10)]*6, [True]*6) == (True, D(60))
    assert verify_coverage_area(D(60), [D(10)]*5+[D(5)], [True]*5+[False]) == (True, None)
    assert verify_coverage_area(D(60), [D(12)]*5+[D(5)], [True]*5+[False]) == (False, None)
    active = [[(True,D(100),D(2))],[(True,D(50),D(2))]]
    assert verify_quantities(active,[D(2),D(2)],D(4))
    assert not verify_quantities(active,[D(1),D(2)],D(4))
    assert not verify_quantities(active,[None,D(2)],D(4))
    assert not verify_quantities([[(True,D(0),D(2))],active[1]],[D(2),D(2)],D(4))
    assert not verify_quantities([[(True,D(100),D(0))],active[1]],[D(0),D(2)],D(2))
    missing = [active[0],[(True,None,None)]]
    assert verify_quantities(missing,[D(2),None],None)
    assert not verify_quantities(missing,[D(2),D(0)],None)
    unused = [active[0],[(False,None,D(0))]]
    assert verify_quantities(unused,[D(2),D(0)],D(2))
    assert not verify_quantities([active[0],[(False,D(0),D(0))]],[D(2),D(0)],D(2))
    assert not verify_quantities([active[0],[(False,None,D(1))]],[D(2),D(1)],D(3))
    return 14


def main():
    data = json.loads((ROOT / 'validation/sizing-v1/chart.json').read_text(), parse_float=D)
    with localcontext() as ctx:
        ctx.prec = 80
        maximum = 0.
        cases = []
        # Reuse the fixed nominal #199 synthetic chart; adapt one calf to 300mm.
        sizes = data['sizes']
        bodies = data['body_table']['data']['bodies']
        sr = [r['dimensions'] for r in sizes[0]['data']['regions']]
        areas = [D(r['length_mm']) * D(r['circumference_mm']) for r in sr]
        calf_area = D(300) * D(sr[2]['circumference_mm'])
        areas[2] = calf_area
        whole = sum(areas)
        for n, a, p in [(300, 220, 220), (220, 220, 220), (300, 300, 220)]:
            n, a, p = map(D, (n, a, p))
            m, u, gaps = complement(D(300), [(D(0), n)])
            stretch = a / n
            area_parts = (calf_area * m / 300, calf_area * u / 300)
            len_parts = tuple(D(150) * x / whole for x in area_parts)
            mass_parts = tuple(D(4) * x / whole for x in area_parts)
            floating_parts = tuple(float(calf_area) * (float(x)/300.) for x in (m,u))
            floating_lengths = tuple(150. * (v / float(whole)) for v in floating_parts)
            floating_masses = tuple(4. * (v / float(whole)) for v in floating_parts)
            maximum = max(maximum, *(close(x,y) for x,y in zip(floating_parts,area_parts)),
                          *(close(x,y) for x,y in zip(floating_lengths,len_parts)),
                          *(close(x,y) for x,y in zip(floating_masses,mass_parts)),
                          close(math.fsum(floating_parts), calf_area),
                          close(math.fsum(floating_lengths), D(150)*calf_area/whole),
                          close(math.fsum(floating_masses), D(4)*calf_area/whole), close(float(a)/float(n), stretch))
            cases.append(dict(mapped_mm=float(m), unresolved_mm=float(u), axial_stretch=float(stretch),
                              projection_gap_mm=float(a-p), unresolved_reference_area_m2=float(area_parts[1]/D(1e6)),
                              unresolved_effective_length_m=float(len_parts[1]), unresolved_retained_g=float(mass_parts[1])))
        assert cases[0]['unresolved_mm'] == 0 and cases[0]['axial_stretch'] < 1
        assert cases[1]['unresolved_mm'] == 80 and cases[1]['axial_stretch'] == 1
        assert cases[2]['projection_gap_mm'] == 80 and cases[2]['axial_stretch'] == 1
        comparisons = 0
        region_count = 0
        stretch_range = [float('inf'), 0.]
        for size in sizes:
            rs = [r['dimensions'] for r in size['data']['regions']]
            areas = [D(r['length_mm']) * D(r['circumference_mm']) for r in rs]
            total = sum(areas)
            baseline = tuple((a / total, D(150)*a/total, D(4)*a/total) for a in areas)
            for body in bodies:
                current = []
                for region, target, area in zip(rs, body['data'], areas):
                    l, circumference = D(region['length_mm']), D(region['circumference_mm'])
                    assert region['region'] == target['region']
                    axial = D(target['length_mm'])/l
                    hoop = D(target['circumference_mm'])/circumference
                    stretch_range[0] = min(stretch_range[0],float(axial),float(hoop))
                    stretch_range[1] = max(stretch_range[1],float(axial),float(hoop))
                    maximum = max(maximum, close(float(target['length_mm'])/float(l), axial),
                                  close(float(target['circumference_mm'])/float(circumference), hoop))
                    current.append((area/total, D(150)*area/total, D(4)*area/total))
                    region_count += 1
                assert tuple(current) == baseline
                numeric = [(float(a)/float(total),150.*(float(a)/float(total)),4.*(float(a)/float(total))) for a in areas]
                for row, expected_row in zip(numeric,current):
                    maximum = max(maximum,*(close(a,b) for a,b in zip(row,expected_row)))
                for i, expected in enumerate([D(1), D(150), D(4)]):
                    maximum = max(maximum, close(math.fsum(row[i] for row in numeric), expected))
                comparisons += 1
        mapped, unresolved, gaps = complement(D(300), [(D(10),D(100)),(D(150),D(290))])
        assert mapped == 230 and unresolved == 70 and gaps == [(0,10),(100,150),(290,300)]
        # Negative interval tests are independent exact decimal predicates.
        for invalid in [[(D(0),D(301))],[(D(100),D(99))],[(D(0),D(200)),(D(199),D(300))]]:
            try:
                complement(D(300),invalid)
            except AssertionError:
                pass
            else:
                raise AssertionError('invalid reference interval accepted')
        # Explicit nonuniform material allocation differs from area allocation;
        # a missing mapped ratio is not zero or inferred from 220/300.
        explicit = [D(2)*D('.25'), D(2)*D('.75'), D(2)]
        assert explicit == [D('.5'), D('1.5'), D(2)] and sum(explicit) == 4
        print('REGIONAL_STRAIN_218_ORACLE_PASS',json.dumps(dict(
            fixed_300_to_220=cases,body_size_comparisons=comparisons,regional_rows=region_count,
            nominal_stretch_range=stretch_range,gapped_mapped_mm=float(mapped),gapped_unresolved_mm=float(unresolved),
            explicit_nonuniform_mapped_g=float(explicit[0]+explicit[2]),explicit_nonuniform_unresolved_g=float(explicit[1]),
            max_relative_error=maximum,invalid_interval_controls=3,review_identity_and_quantity_controls=review_controls(),
            scope='Independent Decimal synthetic formula replay; actual Rust integration must run separately'),sort_keys=True))


if __name__ == '__main__':
    main()
