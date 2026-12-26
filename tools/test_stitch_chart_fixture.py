"""Independent exact-rational oracle for the frozen #192 supplied-chart data.

No production Rust code is imported/executed and no physical or host claim
follows from these tests. The oracle uses absolute rational coordinates and
independent Gram-matrix inversion to cross-check the relative-lift Rust plan.
"""
from fractions import Fraction as F
import json
from pathlib import Path
import unittest

FIXTURE = Path(__file__).resolve().parents[1] / "validation/stitch-chart-v1/fixture.json"


def fixture():
    return json.loads(FIXTURE.read_text(encoding="utf-8"), parse_float=F)


def point(c):
    return F(c["needle_whole"]) + F(c["needle_fraction"]), F(c["course_index"]) + F(c["course_fraction"])


def pairs(f, case):
    src = f["base_corners"] if case["triangle"] == "base" else f["retessellated_corners"]
    n = f["chart"]["needle_count"]
    return [(u + case["cycle_shift"] * n, v) for u, v in map(point, src)]


def weighted(rows, weights):
    return tuple(sum(F(w) * F(v) for w, v in zip(weights, axis)) for axis in zip(*rows))


def exact_readback(f, case):
    chart = f["chart"]
    n, c = chart["needle_count"], chart["course_count"]
    coords = pairs(f, case)
    b = tuple(map(F, case["barycentric"]))
    if any(w < 0 or w > 1 for w in b) or sum(b) != 1:
        raise ValueError("invalid barycentrics")
    if max(u for u, _ in coords) - min(u for u, _ in coords) > n:
        raise ValueError("multi-turn")
    a, b1, c1 = coords
    if ((b1[0]-a[0]) * (c1[1]-a[1]) - (b1[1]-a[1]) * (c1[0]-a[0])) == 0:
        raise ValueError("degenerate reference")
    u, v = weighted(coords, b)
    if case["reflect_u"]:
        u = -u
    whole_u = u // 1
    turn, needle = divmod(whole_u, n)
    whole_v = v // 1
    if v < 0 or v > c:
        raise ValueError("nonperiodic course")
    ur, vr = (u % n) / n, v / c
    return {
        "needle_index": needle,
        "needle_fraction": u - whole_u,
        "winding": turn,
        "course_index": whole_v,
        "course_fraction": v - whole_v,
        "uv": [ur, vr],
        "rest_mm": [ur * chart["circumference_mm"], chart["start_mm"] + vr * chart["length_mm"]],
    }


def sub(a, b):
    return tuple(F(x)-F(y) for x, y in zip(a, b))


def dot(a, b):
    return sum(x*y for x, y in zip(a, b))


def barycentric_gram(positions, p):
    a, b, c = positions
    e0, e1, q = sub(b, a), sub(c, a), sub(p, a)
    aa, ab, bb = dot(e0,e0), dot(e0,e1), dot(e1,e1)
    aq, bq = dot(e0,q), dot(e1,q)
    det = aa*bb-ab*ab
    if not det:
        raise ValueError("degenerate surface")
    w1, w2 = (bb*aq-ab*bq)/det, (aa*bq-ab*aq)/det
    w = (1-w1-w2, w1, w2)
    if weighted(positions, w) != tuple(map(F,p)):
        raise ValueError("off surface")
    if any(x < 0 or x > 1 for x in w):
        raise ValueError("outside surface")
    return w


class StitchFixtureTests(unittest.TestCase):
    def setUp(self):
        self.f = fixture()
        self.cases = {c["id"]: c for c in self.f["cases"]}

    def test_ten_frozen_exact_expectations(self):
        self.assertEqual(self.f["schema"], "reachin.stitch-chart-fixture.v1")
        self.assertEqual(len(self.cases), 10)
        for case in self.cases.values():
            with self.subTest(case=case["id"]):
                self.assertEqual(exact_readback(self.f,case),case["expected"])

    def test_wrap_and_negative_cycles_exact_integer_counts(self):
        base = self.cases["seam_interior"]
        before = exact_readback(self.f,base)
        for cycle in [-999999,-17,-1,0,1,17,999998]:
            after = exact_readback(self.f,dict(base,cycle_shift=cycle))
            self.assertEqual(after["winding"],before["winding"]+cycle)
            self.assertEqual(dict(after,winding=before["winding"]),before)
        c = self.cases["exact_crossing"]
        self.assertEqual(exact_readback(self.f,c)["needle_index"],0)
        self.assertEqual(exact_readback(self.f,c)["winding"],1)

    def test_mirror_and_wrong_canonical_uv_average_negative(self):
        base = self.cases["seam_interior"]
        got = exact_readback(self.f,base)
        reflect = exact_readback(self.f,dict(base,reflect_u=True))
        self.assertEqual(reflect["uv"][0],(-got["uv"][0]) % 1)
        self.assertEqual(reflect["uv"][1],got["uv"][1])
        coords = pairs(self.f,base)
        u, v = weighted(coords,base["barycentric"])
        self.assertEqual(-(-u),u)
        bad = weighted([(x % 8 / 8, y / 16) for x,y in coords],base["barycentric"])
        self.assertGreater(abs(bad[0]-got["uv"][0]),F(1,4))

    def test_affine_surface_and_child_gram_solution(self):
        positions = self.f["positions"]
        p = self.f["point"]
        mid = lambda a,b: weighted([a,b],[F(1,2),F(1,2)])
        fine = [mid(positions[0],positions[1]),positions[1],mid(positions[1],positions[2])]
        parents = list(map(point,self.f["base_corners"]))
        self.assertEqual(list(map(point,self.f["retessellated_corners"])),
                         [mid(parents[0],parents[1]),parents[1],mid(parents[1],parents[2])])
        for transform in [
            lambda x,y,z:(x,y,z),
            lambda x,y,z:(x+7,y-3,z+100),
            lambda x,y,z:(-y,x,z),
            lambda x,y,z:(x/4,y*2,z/2),
            lambda x,y,z:(3+2*x+y/2+z/4,-5+x/8+3*y+z/8,7-x/2+y/4+z),
            lambda x,y,z:(-x+1,y,z),
        ]:
            apply = lambda q: transform(*map(F,q))
            b = barycentric_gram(list(map(apply,positions)),apply(p))
            f = barycentric_gram(list(map(apply,fine)),apply(p))
            self.assertEqual(b,tuple(self.cases["seam_interior"]["barycentric"]))
            self.assertEqual(f,tuple(self.cases["retessellated_same_material"]["barycentric"]))
            self.assertEqual(weighted(parents,b),weighted(list(map(point,self.f["retessellated_corners"])),f))

    def test_legacy_degenerate_outside_and_invalid_counts_controls(self):
        base = self.cases["seam_interior"]
        f = fixture()
        f["base_corners"][2]["course_index"] = 4
        with self.assertRaisesRegex(ValueError,"degenerate reference"):
            exact_readback(f,base)
        f = fixture()
        f["base_corners"][1]["needle_whole"] += 16
        with self.assertRaisesRegex(ValueError,"multi-turn"):
            exact_readback(f,base)
        with self.assertRaisesRegex(ValueError,"invalid barycentrics"):
            exact_readback(self.f,dict(base,barycentric=[F(-1,10),F(3,5),F(1,2)]))
        with self.assertRaisesRegex(ValueError,"degenerate surface"):
            barycentric_gram([[0,0,0],[1,0,0],[2,0,0]],[F(1,2),0,0])
        with self.assertRaisesRegex(ValueError,"off surface"):
            barycentric_gram([[0,0,0],[1,0,0],[0,1,0]],[F(1,2),F(1,2),1])
        with self.assertRaisesRegex(ValueError,"outside surface"):
            barycentric_gram([[0,0,0],[1,0,0],[0,1,0]],[F(3,4),F(3,4),0])

    def test_exact_interior_can_round_to_float_endpoint_negative(self):
        # Construct the true material distances independently in rational
        # arithmetic, then exhibit the IEEE-754 readback alias. A valid
        # endpoint cannot be substituted for any of these positive distances.
        chart = self.f["chart"]
        smallest = F(1, 2**1074)
        n, c = chart["needle_count"], chart["course_count"]
        self.assertGreater(smallest/n, 0)
        self.assertGreater(smallest/c, 0)
        self.assertEqual(float(smallest/n), 0.0)
        self.assertEqual(float(smallest/c), 0.0)

        tiny_course = F(1, 2**58)
        v = tiny_course/c
        exact_axial = chart["start_mm"] + v*chart["length_mm"]
        self.assertGreater(exact_axial, chart["start_mm"])
        self.assertGreater(float(v), 0.0)
        self.assertEqual(float(exact_axial), float(chart["start_mm"]))

        tiny_needle = F("8e-100")
        u = tiny_needle/n
        exact_hoop = u*F("1e-300")
        self.assertGreater(exact_hoop, 0)
        self.assertGreater(float(u), 0.0)
        self.assertEqual(float(exact_hoop), 0.0)

        self.assertEqual(float(F(0, n)), 0.0)
        self.assertEqual(float(F(chart["start_mm"])), 40.0)
        self.assertEqual(float(F(chart["start_mm"] + chart["length_mm"])), 200.0)
        self.assertEqual(float(F(1, 4)/n * chart["circumference_mm"]), 2.5)
        self.assertEqual(float(F(chart["start_mm"]) + F(1, 4)/c * chart["length_mm"]), 42.5)
        almost_one = 1 - F(1, 2**53)
        self.assertLess((n-1+almost_one)/n, 1)
        self.assertLess((c-1+almost_one)/c, 1)
        self.assertEqual(float((n-1+almost_one)/n), 1.0)
        self.assertEqual(float((c-1+almost_one)/c), 1.0)

    def test_side_identity_and_reference_not_world_or_render_uv(self):
        left = self.cases["seam_interior"]
        right = self.cases["same_material_right"]
        self.assertEqual(exact_readback(self.f,left),exact_readback(self.f,right))
        self.assertNotEqual(left["side"],right["side"])
        # Stable authored rest data is shared by all transformations; not
        # recomputed from body length, positions, camera, or geometry.
        self.assertEqual(self.f["chart"]["needle_count"],8)
        self.assertEqual(self.f["chart"]["course_count"],16)
        self.assertEqual(self.f["chart"]["rest_revision"],3)
        self.assertEqual(self.f["chart"]["mapping_version"],7)
        # The actual runtime fallback/identity checks are in authored Rust
        # tests; this oracle does not claim to have tested those APIs.


if __name__ == "__main__":
    unittest.main()
